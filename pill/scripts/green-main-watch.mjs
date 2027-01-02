#!/usr/bin/env node
// green-main-watch: the post-merge green-main watcher (wiki
// `engineering/merge-train-and-throughput`, Phase 2). The merge train
// (pill-merge-train.mjs) verifies a batch only on the paths it changed and
// trusts Step 4 receipts for the rest, so a cross-lane interaction can still
// land red. This runs the full suite on every new `origin/main` and, when it
// is red, finds the commit that turned it red.
//
//   node pill/scripts/green-main-watch.mjs [--once] [--interval 300] [--dry-run] [--json]
//        [--repo DIR] [--remote origin] [--main main] [--holder thr_...]
//        [--state-seq N | --state-file FILE] [--last-green SHA]
//        [--suite scripts,rust-pill,rust-node,windows-msvc,app,app-unit,app-browser,e2e] [--browser-shard K/N]
//        [--step 'name=cmd']... [--verify-cmd CMD] [--hosted-repo OWNER/NAME]
//        [--revert off|queue|main] [--incident-channel ops/deploys] [--log-dir DIR] [--log-keep 200]
//        [--break-stale-lock MIN] [--reclaim-own]
//   node pill/scripts/green-main-watch.mjs --init-state      (posts the state post, prints its seq)
//   node pill/scripts/green-main-watch.mjs --self-test       (runs the offline suite)
//
// One tick, in order:
//   1. Take the watcher's lock on its state (the state post's `lock` label by
//      compare-and-set, as the merge train's lane locks; or a lock file next to
//      --state-file). Busy: exit 3, nothing touched. The lock's `claimed_at` is
//      refreshed before every install and before and after every step, so
//      only a dead watcher's lock goes stale (--break-stale-lock, 180 min);
//      every state write is fenced on this run's claim. --reclaim-own takes
//      back one this holder's dead run left, as the train's.
//   2. Fetch main, and read how the HOSTED_WORKFLOWS last ended there: GitHub
//      alone can run them (a real Windows), and a red run on main tells nobody.
//      The newest push run that passed or failed counts. One cancelled for
//      another run says nothing; one cancelled for none is red (a job out of
//      time ends so). One being run again is neither red nor green until it
//      ends. Red: one P1 incident with the run, the commits since the last
//      one that passed and nobody blamed; a reply for each later red run;
//      resolved once one passes. They end long after their push, so this is
//      asked every tick, before the head is looked at, and never holds
//      `last_green` back. An answer GitHub refuses (its limit for callers with
//      no login is per address, and sandboxes share theirs) is a note, neither
//      red nor green. The repository is --remote's; for a remote not on GitHub
//      (a local clone pinned to one commit) --hosted-repo names it, and its
//      `main` is read whatever --main is. Then, at `last_green` already: idle.
//   3. Run the full suite on main's head in a throwaway worktree: every step,
//      one red step hiding none after it (a step whose `needs` failed is
//      skipped). A step killed by a timeout or signal runs once more, in one
//      run with the steps skipped behind it, so they are judged when it
//      passes; killed again it is neither red nor green this tick
//      (`infra-error`, nobody blamed), and so is a step its retry skips (a
//      need that passed before failed). A step that only `uses` one killed
//      twice runs without it and is judged, on head and on every commit below.
//      Every step is judged on its own from here.
//   4. A step that passes resolves its own open incident at once, even while
//      another step is red; not one that passed without a step it `uses`, as
//      the tests that want that one were skipped. `last_green` moves to head
//      only when every step passed.
//   5. A red step with its incident open: one "still red" reply per new head;
//      no second bisect. (An incident filed with no green commit to bisect
//      from is bisected again, and superseded, once one is known: once per
//      baseline and head, `rebisect_at`.)
//   6. A newly red step: checked on `last_green` first (red there too: the box
//      or a flaky test changed, `base-red`, P1, no culprit). Then bisect the
//      first-parent commits `last_green..head` (one per merge-train merge) on
//      that step alone (a culprit another step already found this tick, and
//      its parent, first; a commit where a step it `needs` fails is skipped,
//      not red, and so is one where it passes without a step it `uses`, unless
//      it was red on head without that one too; a culprit not pinned down to
//      one commit is named with its candidates and never reverted), and run
//      the culprit once more (green this time: `flaky`, P1, no revert; a step
//      it needs failing there, or a pass without one it uses that its red run
//      had, settles nothing: once more again, and still unsettled the culprit
//      is not pinned, as above). Candidates the bisect never ran are told from
//      those it could not check in full. Red on head with a step it `uses` that
//      the culprit's red run was without, the incident says so and lists the
//      skipped commits as candidates too (label `also_candidates`).
//      A regression files a P0 incident on `ops/deploys` (labels
//      kind=incident severity=p0 status=open source=green-main-watch culprit
//      last_green red_head step) and replies on the culprit's `waves/merges`
//      root when its merge names one. Its incident is in the state as soon as
//      it is filed. A refused incident post records nothing (the next tick
//      files it again) and exits 1.
//   7. --revert queue: a clean revert commit of the culprit on head (git
//      plumbing, `merge-tree --merge-base`), checked on the failing step,
//      pushed to `wip/green-main-revert-<sha>` and enqueued as a p0 root on
//      `waves/merges` in the culprit's lane: the train lands it like any other
//      branch, no lane blocked. --revert main: pushed onto main itself under
//      `main-push` (#15957), fast-forward only. If main moved, main-push is let
//      go, the revert made again on the new main and checked again, then
//      main-push taken again (at most 3 times): what lands is always what was
//      checked. A revert that conflicts or stays red is said on the incident,
//      not pushed. Neither push goes without the merge train's AI attribution
//      guard: a runner whose git identity is AI-attributed makes no revert,
//      and the revert commit is scanned (wip-common.sh) right before it goes
//      up; a hit (or a check that cannot run) is said on the incident, not
//      pushed, and a dry run says what it would hold. A refused main-push
//      release is tried again. One revert per culprit: a later step it broke
//      names the step it was checked on.
//   8. Record the state and let the lock go: `last_green`, `last_checked`,
//      `red_head` (only once every red step is on record, nothing killed twice
//      or unsettled, and every skipped step sits behind a red one), one
//      `inc.<step>=<seq>|<kind>|<culprit>|<revert>` label per open incident
//      (`|maybe-mended` after it where the culprit may be mended already),
//      and `incident`/`red_step`/`culprit` mirroring the first (a
//      hosted workflow's incident has its `inc.*` label alone).
//
// The state post is a root in `ops/deploys` labelled `kind=green-main-watch`,
// `lock=free` (make it with --init-state). An ephemeral Boat box keeps
// nothing, so the board is where `last_green` lives; --state-file is for a
// warm box of its own or tests. With neither, the first run seeds from
// --last-green (kept even when that tick is red) or from a green head.
//
// Suite (default, the CI's Boat and Chrome jobs together; Chrome must be on
// the box or found by pill/client/sync/bench/chrome.sh): `scripts` every
// pill/scripts/tests/*.test.mjs, as the merge train's `scripts:node` step (its
// drift guards read the whole tree, so any lane's merge can turn them red; none
// found is red too), `rust-pill` pill/ workspace nextest (profile boat) without
// pill-hub, pill-hub's own tests in pruned batches
// (pill/scripts/boat-hub-tests.sh, so its test binaries never fill the disk at
// once; the pill-gateway and pill-watchdog they run built first, and 1.5 times
// --step-timeout) + doc tests, `rust-node` pill-node's workspace nextest,
// `windows-msvc` the Windows compile and clippy ratchet cross-checked from Linux
// (pill/scripts/ci/check-windows-msvc.sh, which sets itself up: root or
// passwordless sudo, for Clang 19), `e2e: build` (the release pill-hub and
// clients, via pill/e2e/scripts/offbox-verify.sh, 1.5 times --step-timeout),
// `e2e: build pill-node` (the release pill-node beside that pill-hub; not with
// PILL_E2E_BUILD_NODE=0, nor for `app-unit` alone unless the box says 1, as no
// test there starts one), a step of its own so that one that does not build
// turns main red by itself: the browser tests and pill-e2e run all the same,
// those of their tests that start a real node skipped (so a pass then resolves
// no incident of theirs), `app` the boot gate's tests
// on the built client/app/dist
// (pill/scripts/tests/app-boot-gate.sh, Chrome required:
// its negative controls and the real app), pill/client/app `npm test`
// (Chrome tests included) and its swipe-back browser tests again in a full
// Chrome (`npm run test:full-chrome`: chrome.sh's headless shell has no
// overscroll Back of its own to catch; always chrome.sh --full's, whatever
// CHROME names), all three on the build, `e2e` pill-e2e --fast. `app` takes
// hours, its browser files running one at a time, so it comes in parts too, for
// several boxes at once: `app-unit` (the boot gate, the unit tests and the full
// Chrome's) and `app-browser` (the browser tests; --browser-shard K/N runs the
// K-th of N parts, a step of its own name). Neither is in the default, and
// `app` beside them is the whole. Give each box a state of its own, as a run
// resolves the incidents of steps it does not have, and --hosted-repo to one
// box alone. Each such box runs `e2e: build` itself and knows only its own
// state, so one broken build files a P0 from every box (nine, for `app-unit`
// and eight browser shards; a broken pill-node from the eight), each after a
// bisect of its own: give --revert
// queue or main to one box at most, and leave the others at off.
// --suite picks some, --step adds one, --verify-cmd replaces them all (and step 2's
// look at the hosted workflows, which --suite leaves on). Also as CI: the
// hub's gateway end-to-end test with the real pill-gateway, its tests with the
// real pill-node and the User-Agent a hub stamped as a release sends
// (rust-pill), and pill-node's doc tests and vault_fill tests in Chrome
// (rust-node). A custom step whose name is not its
// own label slug gets a short hash in it, so two never share an incident.
// Loop mode keeps the newest --log-keep verify logs (a week at most). Steps run with
// the merge train's buildVerifyEnv (toolchain variables only, never the board
// token or git credentials) plus CI's env (PILL_HUB_RELEASE_CHECK_MS=0,
// C.UTF-8, RUST_BACKTRACE, line-tables-only debug info in dev builds; test
// builds are left to boat-rust-env.sh, which gives them none on Linux), CHROME and
// PILL_CHROME_BIN when set, and PILL_GREEN_MAIN_{TIP,LAST_GREEN}.
//
// The board is reached through `pill-hub board ... --json` (`PILL_HUB_BIN`,
// `PILL_THREAD_TOKEN`, `PILL_PROJECT`), as the merge train. --dry-run writes
// nothing: no labels, posts, pushes or state; the summary (with the incident it
// would file) goes to stdout for whoever runs it.
//
// Exit: 0 done (idle, green, red reported), 1 failure (infra-error, a refused
// incident post or state write), 2 usage, 3 the watcher's lock is busy.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { hostname, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { AI_GUARD_STEP, LOCKS, acquireLock, aiAttribution, aiSummary, askGit, backoffMs, buildVerifyEnv, commitTree, failureTail, isAncestor, makeGit, makeWorktree, messagesOf, newRunId, prepareNodeModules, releaseLock, revParse, run, runnerAiIdentity } from "./pill-merge-train.mjs";

export const INCIDENT_CHANNEL = "ops/deploys";
export const MERGES_CHANNEL = "waves/merges";
export const STATE_KIND = "green-main-watch";
/** State labels the watcher owns on its post (or keys in its file). */
export const STATE_KEYS = Object.freeze(["last_green", "last_checked", "red_head", "red_step", "culprit", "incident", "rebisect_at"]);
export const REVERT_MODES = Object.freeze(["off", "queue", "main"]);
const LOG_TAIL_LINES = 60;
const USAGE = `usage: node pill/scripts/green-main-watch.mjs [--once] [--interval SECS] [--dry-run] [--json]
       [--repo DIR] [--remote origin] [--main main] [--holder ID]
       [--state-seq N | --state-file FILE] [--last-green SHA]
       [--suite scripts,rust-pill,rust-node,windows-msvc,app,app-unit,app-browser,e2e] [--browser-shard K/N]
       [--step NAME=CMD]... [--verify-cmd CMD] [--step-timeout SECS] [--hosted-repo OWNER/NAME]
       [--revert off|queue|main] [--incident-channel CHANNEL] [--break-stale-lock MIN] [--reclaim-own] [--log-dir DIR] [--log-keep N]
       node pill/scripts/green-main-watch.mjs --init-state | --self-test | --help
A live run needs a stable holder (--holder, PILL_GREEN_MAIN_HOLDER or PILL_THREAD) and a state (--state-seq or --state-file).
Never pass --reclaim-own to scheduled or overlapping --once ticks: it takes this holder's lock from a run that may still be alive.`;

export class UsageError extends Error {}

/** The tick stopped without blaming anyone (`infra-error`). */
export class TickAbort extends Error {
  constructor(status, detail = {}) {
    super(`${status}${detail.step ? ` at ${detail.step}` : ""}`);
    this.status = status;
    this.detail = detail;
  }
}

// ---------------------------------------------------------------------------
// Arguments

export function parseArgs(argv, env = process.env) {
  const opts = {
    once: false,
    dryRun: false,
    json: false,
    repo: null,
    remote: "origin",
    main: "main",
    holder: env.PILL_GREEN_MAIN_HOLDER || env.PILL_THREAD || null,
    stateSeq: env.PILL_GREEN_MAIN_STATE_SEQ ? int(env.PILL_GREEN_MAIN_STATE_SEQ, "PILL_GREEN_MAIN_STATE_SEQ") : null,
    stateFile: null,
    lastGreen: null,
    suite: null,
    browserShard: null,
    hostedRepo: null,
    steps: [],
    verifyCmd: env.PILL_GREEN_MAIN_VERIFY_CMD || null,
    stepTimeoutMs: 90 * 60_000,
    revert: "off",
    incidentChannel: INCIDENT_CHANNEL,
    breakStaleLockMin: 180,
    reclaimOwn: false,
    interval: 300,
    logDir: null,
    logKeep: 200,
    gitTimeoutMs: 120_000,
    lockRetries: 20,
    lockWaitMs: 15_000,
    initState: false,
    selfTest: false,
    help: false,
  };
  const valued = {
    "--repo": (v) => (opts.repo = v),
    "--remote": (v) => (opts.remote = v),
    "--main": (v) => (opts.main = v),
    "--holder": (v) => (opts.holder = v),
    "--state-seq": (v) => (opts.stateSeq = int(v.replace(/^#/, ""), "--state-seq")),
    "--state-file": (v) => (opts.stateFile = v),
    "--last-green": (v) => (opts.lastGreen = v),
    "--suite": (v) => (opts.suite = v.split(",").map((s) => s.trim()).filter(Boolean)),
    "--browser-shard": (v) => (opts.browserShard = v),
    "--hosted-repo": (v) => (opts.hostedRepo = v),
    "--step": (v) => opts.steps.push(parseStep(v)),
    "--verify-cmd": (v) => (opts.verifyCmd = v),
    "--step-timeout": (v) => (opts.stepTimeoutMs = int(v, "--step-timeout") * 1000),
    "--revert": (v) => (opts.revert = v),
    "--incident-channel": (v) => (opts.incidentChannel = v),
    "--break-stale-lock": (v) => (opts.breakStaleLockMin = int(v, "--break-stale-lock")),
    "--interval": (v) => (opts.interval = int(v, "--interval")),
    "--log-dir": (v) => (opts.logDir = v),
    "--log-keep": (v) => (opts.logKeep = int(v, "--log-keep")),
    "--git-timeout": (v) => (opts.gitTimeoutMs = int(v, "--git-timeout") * 1000),
  };
  const switches = {
    "--once": () => (opts.once = true),
    "--dry-run": () => (opts.dryRun = true),
    "--json": () => (opts.json = true),
    "--init-state": () => (opts.initState = true),
    "--reclaim-own": () => (opts.reclaimOwn = true),
    "--self-test": () => (opts.selfTest = true),
    "--help": () => (opts.help = true),
    "-h": () => (opts.help = true),
  };
  for (let i = 0; i < argv.length; i++) {
    let word = argv[i];
    let inline = null;
    const eq = word.indexOf("=");
    if (word.startsWith("--") && eq > 0) {
      inline = word.slice(eq + 1);
      word = word.slice(0, eq);
    }
    if (valued[word]) {
      const value = inline ?? argv[++i];
      if (value === undefined) throw new UsageError(`${word} needs a value`);
      valued[word](value);
    } else if (switches[word] && inline === null) switches[word]();
    else throw new UsageError(`unknown argument: ${argv[i]}`);
  }
  if (opts.help || opts.selfTest || opts.initState) return opts;
  if (!REVERT_MODES.includes(opts.revert)) throw new UsageError(`--revert is one of ${REVERT_MODES.join(", ")}`);
  if (opts.stateSeq !== null && opts.stateFile) throw new UsageError("--state-seq and --state-file: one state, not two");
  if (opts.suite) for (const s of opts.suite) if (!SUITES.includes(s)) throw new UsageError(`--suite: unknown ${s} (${SUITES.join(", ")})`);
  if (opts.browserShard !== null) {
    const [, k, n] = /^([1-9]\d{0,3})\/([1-9]\d{0,3})$/.exec(opts.browserShard)?.map(Number) ?? [];
    if (!k || k > n) throw new UsageError("--browser-shard is K/N, whole numbers with 1 <= K <= N");
    if (!opts.suite?.includes("app-browser") || opts.suite.includes("app")) throw new UsageError("--browser-shard is for --suite app-browser (app runs every browser test)");
  }
  if (opts.hostedRepo !== null) {
    if (!/^[\w-][\w.-]*\/[\w-][\w.-]*$/.test(opts.hostedRepo)) throw new UsageError("--hosted-repo is OWNER/NAME on GitHub");
    if (opts.verifyCmd) throw new UsageError("--hosted-repo and --verify-cmd: a verify command looks at no hosted workflow");
  }
  if (opts.lastGreen !== null && !/^[0-9a-f]{7,64}$/i.test(opts.lastGreen)) throw new UsageError("--last-green is a commit sha");
  if (opts.breakStaleLockMin < 1) throw new UsageError("--break-stale-lock is at least 1 minute");
  if (opts.interval <= 0) throw new UsageError("--interval is at least 1 second");
  if (opts.stepTimeoutMs <= 0) throw new UsageError("--step-timeout is at least 1 second");
  if (opts.logKeep < 1) throw new UsageError("--log-keep is at least 1");
  if (!opts.dryRun) {
    if (!opts.holder) throw new UsageError("a live run needs a stable holder: --holder, PILL_GREEN_MAIN_HOLDER or PILL_THREAD");
    if (opts.stateSeq === null && !opts.stateFile) throw new UsageError("a live run needs a state: --state-seq N (the board) or --state-file FILE");
  }
  if (!opts.holder) opts.holder = `green-main-watch@${hostname()}`;
  return opts;
}

function int(value, name) {
  const n = Number.parseInt(value, 10);
  if (!Number.isFinite(n) || String(n) !== String(value).trim()) throw new UsageError(`${name} is a whole number`);
  return n;
}

/** `name=cmd` (cwd the repository root) or `name@dir=cmd`. */
export function parseStep(text) {
  const m = /^([^=@]+?)(?:@([^=]+))?=(.+)$/s.exec(text);
  if (!m) throw new UsageError(`--step is NAME=CMD or NAME@DIR=CMD, not ${text}`);
  return { name: m[1].trim(), cwd: (m[2] || ".").trim(), cmd: m[3] };
}

// ---------------------------------------------------------------------------
// The suite

export const SUITES = Object.freeze(["scripts", "rust-pill", "rust-node", "windows-msvc", "app", "app-unit", "app-browser", "e2e"]);
/** The workflows only GitHub's own runners can run (a real Windows), required by nothing: a red one on main is seen here or nowhere. */
export const HOSTED_WORKFLOWS = Object.freeze(["windows-smoke.yml", "windows-gateway-smoke.yml"]);
const hostedStep = (file) => `github: ${file}`;
/** Run from the root. The files are found in the tree checked out, so a new one runs unasked; none is a failure, not a pass. */
const SCRIPTS_NODE_TESTS = 'set -- pill/scripts/tests/*.test.mjs && { [ -f "$1" ] || { echo "no pill/scripts/tests/*.test.mjs to run" >&2; exit 1; }; } && node --test "$@"';
/** The hub's tests with the real pill-node, as CI's rust-workspace runs them: it builds the node and finds the tests. */
const REAL_NODE_TESTS = "pill/scripts/ci/real-node-tests.sh";
const RUST_SETUP = "bash scripts/boat-rust-tools.sh >&2 && . scripts/boat-rust-env.sh && export PATH=\"$HOME/.local/bin:$PATH\"";
/**
 * CI's own env (.github/workflows/ci.yml `env:`), so a step runs as it does there: no hub asks releases.pill.dev, one
 * collation. No CARGO_PROFILE_TEST_DEBUG: boat-rust-env.sh keeps one already set, and its own 0 on Linux is what keeps
 * the test binaries small enough for the sandbox's disk.
 */
export const CI_ENV = Object.freeze({
  CI: "1",
  LANG: "C.UTF-8",
  LC_ALL: "C.UTF-8",
  RUST_BACKTRACE: "1",
  CARGO_PROFILE_DEV_DEBUG: "line-tables-only",
  PILL_HUB_RELEASE_CHECK_MS: "0",
});
/** The workspace run's JUnit, moved aside: boat-hub-tests.sh's first batch writes to the same path (run from pill/). */
const KEEP_WORKSPACE_JUNIT = 'junit="${CARGO_TARGET_DIR:-target}/nextest/boat/junit" && { [ ! -f "$junit.xml" ] || mv -f "$junit.xml" "$junit-workspace.xml"; }';
/**
 * What pill-hub's own step builds before its batches. The hub's tests run the pill-gateway and pill-watchdog they find
 * beside the hub's program, and a bisect probe runs this step alone in a worktree another commit was built in: not built
 * again here, the red head's would fail the green commits too. The hub's examples are only compiled, as a whole-workspace
 * run does. In the test profile, whose dependencies the batches share.
 */
const HUB_SIBLINGS = "cargo build --locked --profile test -p pill-gateway -p pill-watchdog && cargo build --locked --profile test -p pill-hub --examples";
/** A hub built as a release is, and the one test that tells it from one built from source. Renamed away, that is red, not a pass. */
const HUB_STAMPED = "PILL_BUILD_VERSION=1.0.1 cargo nextest run --locked --no-tests=fail -p pill-hub --test fleet -E 'test(=outbound_user_agent::a_stamped_hub_names_its_release_unless_run_with_demo_seats)'";
/** pill-hub's step took 78 of the default 90 minutes: half as long again, still under the watcher's 180-minute stale lock. */
const HUB_TIMEOUT_FACTOR = 1.5;
/** Chrome for the browser tests, as pill/e2e/scripts/offbox-verify.sh `chrome()` finds it (run from pill/client/app). */
const APP_CHROME = 'CHROME="${CHROME:-${PILL_CHROME_BIN:-$(sh ../sync/bench/chrome.sh)}}" && export CHROME && PILL_CHROME_BIN="$CHROME" && export PILL_CHROME_BIN';
/** The boot gate's own tests in Chrome (a missing Chrome a failure, not a skip) and on the app `e2e: build` built (run from the root). */
const APP_BOOT_GATE = 'CHROME="${CHROME:-${PILL_CHROME_BIN:-$(sh pill/client/sync/bench/chrome.sh)}}" && export CHROME && APP_BOOT_GATE_REQUIRED=1 APP_BOOT_GATE_DIST=pill/client/app/dist bash pill/scripts/tests/app-boot-gate.sh';

/** The release build without pill-node, which is a step of its own (below): one that does not build holds up nothing here. */
const E2E_BUILD = "PILL_E2E_BUILD_NODE=0 bash pill/e2e/scripts/offbox-verify.sh build";
/** It took 78 of the default 90 minutes on a slow box. */
const E2E_BUILD_TIMEOUT_FACTOR = 1.5;
const E2E_BUILD_NODE = "e2e: build pill-node";
/**
 * The release pill-node, put beside pill-hub where the browser tests and pill-e2e look for it (run from pill/), or not
 * built: as PILL_E2E_BUILD_NODE says, `byDefault` when it says nothing. Spelled out here, not in offbox-verify.sh, so
 * that a bisect builds it on the commits from before this step too. The one there goes first, whatever follows: the
 * worktree keeps target/ from commit to commit, and a test would take another commit's pill-node for this one's.
 */
const e2eBuildNode = (byDefault) =>
  `rm -f target/release/pill-node && if [ "\${PILL_E2E_BUILD_NODE:-${byDefault}}" != 1 ]; then echo "pill-node not built: the tests that start a real one skip"; else ${RUST_SETUP} && (cd crates/node && cargo build --release --bin pill-node) && mkdir -p target/release && cp crates/node/target/release/pill-node target/release/pill-node; fi`;

/**
 * The environment the suite's steps run in: the merge train's buildVerifyEnv
 * (toolchain variables only, never the board token or git credentials), CI's
 * env, Chrome when the box names it, and the watcher's own variables.
 */
export function suiteEnv(baseEnv = process.env, { tip = "", lastGreen = "" } = {}) {
  const chrome = {};
  for (const k of ["CHROME", "PILL_CHROME_BIN"]) if (baseEnv[k]) chrome[k] = baseEnv[k];
  return buildVerifyEnv(baseEnv, { ...CI_ENV, ...chrome, PILL_GREEN_MAIN_TIP: tip, PILL_GREEN_MAIN_LAST_GREEN: lastGreen || "" });
}

/**
 * The full post-merge suite for a tree (`fs.exists`), in order: cheap and
 * broad first. Each: { name, suite, cwd, cmd, pkg?, needs?, uses?,
 * timeoutFactor? } (that many times --step-timeout). `e2e: build`
 * builds the release pill-hub and the clients the app's browser tests and
 * pill-e2e drive, so it runs before both and each `needs` it. Some of their
 * tests start the pill-node `e2e: build pill-node` makes and skip without one,
 * so they `uses` it: it runs before them, and red it does not hold them up.
 */
export function fullSuite(fs, { suite = null, browserShard = null, extra = [], verifyCmd = null } = {}) {
  if (verifyCmd) return [{ name: "verify-cmd", suite: "custom", cwd: ".", cmd: verifyCmd }];
  const want = (s) => !suite || suite.includes(s);
  // A part of `app`, for who names it; `app` itself runs everything in both.
  const part = (s) => !want("app") && want(s);
  const appOrUnit = want("app") ? "app" : want("app-unit") ? "app-unit" : null;
  const steps = [];
  // The merge train runs these only for a change to pill/scripts/*.mjs (and two of the drift guards for some others),
  // yet the guards hold its tables to the whole tree. By the train itself, not the tests' folder: that gone is red.
  if (want("scripts") && fs.exists("pill/scripts/pill-merge-train.mjs")) {
    steps.push({ name: "pill/scripts: node tests", suite: "scripts", cwd: ".", cmd: SCRIPTS_NODE_TESTS });
  }
  if (want("rust-pill") && fs.exists("pill/Cargo.toml")) {
    const profile = fs.exists("pill/.config/nextest.toml") ? " --profile boat" : "";
    // pill-hub's test binaries each link the whole hub: built at once with the rest they can fill the disk (os error 28),
    // so boat-hub-tests.sh builds, runs and deletes them a batch at a time. A tree without it runs the workspace whole.
    const hubBatches = fs.exists("pill/scripts/boat-hub-tests.sh");
    steps.push({ name: "rust: pill workspace nextest", suite: "rust-pill", cwd: "pill", cmd: `${RUST_SETUP} && cargo nextest run --locked${profile} --no-fail-fast${hubBatches ? " --workspace --exclude pill-hub" : ""}` });
    if (hubBatches) steps.push({ name: "rust: pill-hub nextest", suite: "rust-pill", cwd: "pill", timeoutFactor: HUB_TIMEOUT_FACTOR, cmd: `${RUST_SETUP} && ${KEEP_WORKSPACE_JUNIT} && ${HUB_SIBLINGS} && sh scripts/boat-hub-tests.sh` });
    steps.push({ name: "rust: pill workspace doc tests", suite: "rust-pill", cwd: "pill", cmd: `${RUST_SETUP} && cargo test --doc --locked` });
    // CI's rust-workspace job: the hub starts the real pill-gateway (crates/hub/tests/gateway.rs, ignored under nextest).
    if (fs.exists("pill/crates/hub/tests/gateway.rs")) {
      steps.push({ name: "rust: hub gateway end-to-end", suite: "rust-pill", cwd: "pill", cmd: `${RUST_SETUP} && cargo build --locked -p pill-gateway && cargo test --locked -p pill-hub --test gateway -- --include-ignored --test-threads=1` });
    }
    // Likewise the real pill-node: the hub's tests ignored for want of PILL_NODE_BIN, which the script builds and names.
    if (fs.exists(REAL_NODE_TESTS)) {
      steps.push({ name: "rust: hub with the real pill-node", suite: "rust-pill", cwd: "pill", cmd: `${RUST_SETUP} && bash scripts/ci/real-node-tests.sh` });
    }
    // CI's hub-stamped job, which the next push to main often cancels. Last here: the stamp builds pill-hub again, and
    // every step before it would build it back.
    if (fs.exists("pill/crates/hub/tests/fleet/outbound_user_agent.rs")) {
      steps.push({ name: "rust: stamped hub's User-Agent", suite: "rust-pill", cwd: "pill", cmd: `${RUST_SETUP} && ${HUB_STAMPED}` });
    }
  }
  if (want("rust-node") && fs.exists("pill/crates/node/Cargo.toml")) {
    const nodeSetup = `(cd ../.. && ${RUST_SETUP}) && . ../../scripts/boat-rust-env.sh && export PATH="$HOME/.local/bin:$PATH"`;
    steps.push({ name: "rust: pill-node workspace nextest", suite: "rust-node", cwd: "pill/crates/node", cmd: `${nodeSetup} && cargo nextest run --locked --workspace --no-fail-fast` });
    // CI runs `cargo test --locked` there, doc tests included; nextest runs none.
    steps.push({ name: "rust: pill-node workspace doc tests", suite: "rust-node", cwd: "pill/crates/node", cmd: `${nodeSetup} && cargo test --doc --locked` });
    // CI's rust-node job too: the vault_fill tests nextest leaves ignored, in a real Chrome.
    if (fs.exists("pill/scripts/ci/vault-fill-chrome.sh")) {
      steps.push({ name: "rust: pill-node vault fill (Chrome)", suite: "rust-node", cwd: "pill/crates/node", cmd: `${nodeSetup} && bash ../../scripts/ci/vault-fill-chrome.sh` });
    }
  }
  // CI's windows-msvc.yml, its command and debug settings: the merge trains push to main, where a red run there tells nobody.
  if (want("windows-msvc") && fs.exists("pill/scripts/ci/check-windows-msvc.sh")) {
    steps.push({ name: "rust: Windows check and clippy (MSVC)", suite: "windows-msvc", cwd: ".", cmd: "CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 bash pill/scripts/ci/check-windows-msvc.sh --clippy" });
  }
  const e2eBuild = (appOrUnit || want("app-browser") || want("e2e")) && fs.exists("pill/e2e/scripts/offbox-verify.sh");
  if (e2eBuild) steps.push({ name: "e2e: build", suite: "e2e", cwd: ".", timeoutFactor: E2E_BUILD_TIMEOUT_FACTOR, cmd: E2E_BUILD });
  // Nothing in `app-unit` starts a pill-node: a box that runs that alone builds none unless told to.
  const usesNode = want("app") || want("app-browser") || want("e2e");
  const e2eNode = e2eBuild && fs.exists("pill/crates/node/Cargo.toml");
  if (e2eNode) steps.push({ name: E2E_BUILD_NODE, suite: "e2e", cwd: "pill", cmd: e2eBuildNode(usesNode ? 1 : 0) });
  const onBuildAndNode = { needs: ["e2e: build"], ...(e2eNode ? { uses: [E2E_BUILD_NODE] } : {}) };
  // The release's boot gate, kept honest on main: its negative controls (a TDZ, the init listener, the reload counter,
  // the watchdog) still fail what they should, and the app the build just made still boots.
  if (appOrUnit && e2eBuild && fs.exists("pill/scripts/tests/app-boot-gate.sh")) {
    steps.push({ name: "client/app: boot gate (Chrome)", suite: appOrUnit, cwd: ".", cmd: APP_BOOT_GATE, needs: ["e2e: build"] });
  }
  if (want("app") && fs.exists("pill/client/app/package.json")) {
    // With the build, its `npm ci` is the install, and its dist is what is tested (`test:built` builds again only when
    // the sources are not the ones it was built from); without it, the verifier installs and `npm test` builds. A bisect
    // checks out commits from before `test:built`: those run `npm test`, as they did.
    const built = e2eBuild && fs.exists("pill/client/app/tools/run-tests.mjs");
    const app = { name: "client/app: npm test (Chrome)", suite: "app", cwd: "pill/client/app", cmd: `${APP_CHROME} && ${built ? "npm run test:built" : "npm test"}` };
    steps.push(e2eBuild ? { ...app, ...onBuildAndNode } : { ...app, pkg: "pill/client/app" });
  }
  // A part of `npm test`, by the runner itself: a commit from before it has none. built-dist.mjs first, as `test:built`:
  // the dist/ tested is the build's, or one made now.
  if ((part("app-unit") || part("app-browser")) && fs.exists("pill/client/app/tools/run-tests.mjs")) {
    const after = e2eBuild ? { needs: ["e2e: build"] } : { pkg: "pill/client/app" };
    const runPart = (args) => `node tools/built-dist.mjs && node tools/run-tests.mjs ${args}`;
    if (part("app-unit")) steps.push({ name: "client/app: test:unit", suite: "app-unit", cwd: "pill/client/app", cmd: runPart("unit"), ...after });
    if (part("app-browser")) {
      // A bisect may reach a commit from before shards: every browser test runs there, slow but no false green.
      const shard = browserShard && fs.exists("pill/client/app/tools/test-shard.mjs") ? ` --shard ${browserShard}` : "";
      steps.push({ name: `client/app: test:browser${browserShard ? ` ${browserShard}` : ""} (Chrome)`, suite: "app-browser", cwd: "pill/client/app", cmd: `${APP_CHROME} && ${runPart(`browser${shard}`)}`, ...(e2eBuild ? onBuildAndNode : after) });
    }
  }
  // By the runner itself: a commit from before it has a chrome.sh that knows no --full.
  if (appOrUnit && e2eBuild && fs.exists("pill/client/app/package.json") && fs.exists("pill/client/app/tools/full-chrome-tests.mjs")) {
    steps.push({ name: "client/app: swipe-back (full Chrome)", suite: appOrUnit, cwd: "pill/client/app", cmd: "npm run test:full-chrome", needs: ["e2e: build"] });
  }
  if (want("e2e") && e2eBuild) {
    steps.push({ name: "e2e: pill-e2e --fast (Chrome)", suite: "e2e", cwd: ".", cmd: "bash pill/e2e/scripts/offbox-verify.sh fast", ...onBuildAndNode });
  }
  for (const s of extra) steps.push({ suite: "custom", ...s });
  return steps;
}

/**
 * The suite's verifier over a throwaway worktree. `verify({ tip, onlyStep, lastGreen, beat })`
 * checks out `tip` and runs:
 * - the whole suite (no `onlyStep`): every step, a red one stopping nothing
 *   (one red step never hides another); a step whose `needs` went red is
 *   skipped, neither red nor green. One it only `uses` and that went red
 *   holds it up no more than any other; one that was killed does, as the
 *   retry runs both again;
 * - or only `onlyStep` and the steps it `needs` and `uses`, the first red one
 *   stopping it, but for a red one it only `uses`: `onlyStep` still runs, red
 *   there is red, and a pass leaves that other failure alone (not ok, and no
 *   failure of `onlyStep`: it was only partly checked). `onlyStep` not planned
 *   at this commit is nothing to run (green);
 * - or `onlySteps` (a retry of killed steps with what was skipped behind
 *   them) and what they `needs` and `uses`, as the whole suite: nothing stops
 *   it, a step whose `needs` went red is skipped. One it `uses` killed again
 *   holds nothing up either.
 * `pastKilled` (with `onlyStep`): one it only `uses` that is killed is as a red
 * one: `onlyStep` runs all the same, and the run is not `infra` for that one.
 * `beat` (or the factory's) runs before each install and before and after
 * each step, so a long suite keeps the watcher's claim fresh.
 * Returns { ok, steps, failures: [{ step, tail, code, signal, timedOut, infra, logFile }],
 * skipped: [names], failed, tail, infra, logFile } (`failed`... from `onlyStep`'s own failure, else one of a
 * step it `needs`, else the first).
 */
export function makeSuiteVerifier({ git, worktree, opts, log = () => {}, fsOf, runStep = runShell, beat: factoryBeat = null }) {
  let n = 0;
  return ({ tip, onlyStep = null, onlySteps = null, pastKilled = false, lastGreen = null, beat = factoryBeat }) => {
    const alive = () => beat && beat();
    alive();
    const dir = worktree.checkout(tip);
    let steps = fullSuite(fsOf(dir), { suite: opts.suite, browserShard: opts.browserShard, extra: opts.steps || [], verifyCmd: opts.verifyCmd });
    if (onlyStep) steps = stepsFor(steps, onlyStep);
    else if (onlySteps) steps = stepsFor(steps, onlySteps);
    const name = `verify-${String(++n).padStart(2, "0")}-${tip.slice(0, 10)}${onlyStep ? "-only" : onlySteps ? "-retry" : ""}`;
    const logFile = join(opts.logDir, `${name}.log`);
    const env = suiteEnv(process.env, { tip, lastGreen });
    let text = `# green-main-watch verify ${tip}${onlyStep ? ` (only ${onlyStep})` : onlySteps ? ` (again: ${onlySteps.join(", ")})` : ""}\n`;
    const failures = [];
    const skipped = [];
    const red = new Set();
    const killed = new Set();
    const prepared = new Set();
    const needed = onlyStep ? needsOf(steps, onlyStep).add(onlyStep) : null;
    const done = () => {
      writeFileSync(logFile, text);
      const first = failures.find((f) => f.step === onlyStep) || failures.find((f) => needed?.has(f.step)) || failures[0];
      const infra = !!first?.infra && !(onlyStep && pastKilled && !needed.has(first.step));
      return first
        ? { ok: false, steps, failures, skipped, failed: first.step, tail: first.tail, code: first.code, signal: first.signal, timedOut: first.timedOut, infra, logFile }
        : { ok: true, steps, failures, skipped, logFile };
    };
    const fail = (step, res) => {
      failures.push({ step: step.name, tail: failureTail(res), code: res.code, signal: res.signal || null, timedOut: !!res.timedOut, infra: !!res.infra, logFile });
      red.add(step.name);
      if (res.infra) killed.add(step.name);
    };
    /** Whether `onlyStep` ends here: not for a red step it only uses (nor, `pastKilled`, a killed one). */
    const stops = (step, res) => !!onlyStep && (needed.has(step.name) || (!!res.infra && !pastKilled));
    for (const step of steps) {
      const blocked = (step.needs || []).find((d) => red.has(d) || skipped.includes(d)) || (onlySteps || pastKilled ? null : (step.uses || []).find((d) => killed.has(d)));
      if (blocked) {
        skipped.push(step.name);
        red.add(step.name);
        text += `\n## ${step.name}: skipped (needs ${blocked}, which did not pass)\n`;
        continue;
      }
      if (step.pkg && !prepared.has(step.pkg)) {
        prepared.add(step.pkg);
        alive();
        const p = prepareNodeModules({ repo: git.repo, dir, pkg: step.pkg, warm: false, env });
        text += `\n## ${step.pkg}: node_modules ${p.how}${p.res ? ` (exit ${p.res.code})\n${p.res.stdout}${p.res.stderr}` : "\n"}`;
        if (!p.ok) {
          fail(step, p.res);
          if (stops(step, p.res)) return done();
          continue;
        }
      }
      log(`verify ${tip.slice(0, 10)}: ${step.name}`);
      alive();
      const started = Date.now();
      const res = runStep(step, { cwd: join(dir, step.cwd), env, timeoutMs: opts.stepTimeoutMs * (step.timeoutFactor || 1) });
      alive();
      text += `\n## ${step.name} (exit ${res.code}${res.timedOut ? ", timed out" : res.signal ? `, ${res.signal}` : ""}, ${Math.round((Date.now() - started) / 1000)}s)\n$ ${step.cmd}\n${res.stdout || ""}${res.stderr || ""}`;
      if (res.code !== 0) {
        fail(step, res);
        if (stops(step, res)) return done();
      }
    }
    return done();
  };
}

function runShell(step, { cwd, env, timeoutMs }) {
  return run("sh", ["-c", step.cmd], { cwd, env, replaceEnv: true, timeoutMs, group: true });
}

/** `name` (or each of a list) and the steps it `needs` or `uses` (at any depth), in suite order; none when not planned here (nothing to run: green). */
export function stepsFor(steps, name) {
  const want = new Set();
  const add = (n) => {
    const step = steps.find((s) => s.name === n);
    if (!step || want.has(n)) return;
    want.add(n);
    for (const dep of [...(step.needs || []), ...(step.uses || [])]) add(dep);
  };
  for (const n of [].concat(name)) add(n);
  return steps.filter((s) => want.has(s.name));
}

/** Every step `name` needs, at any depth, by the planned steps' `needs`; with `uses`, those it only uses too. */
export function needsOf(steps, name, { uses = false } = {}) {
  const byName = new Map(steps.map((s) => [s.name, s]));
  const out = new Set();
  const walk = (n) => {
    const step = byName.get(n);
    for (const d of [...(step?.needs || []), ...((uses && step?.uses) || [])]) {
      if (out.has(d)) continue;
      out.add(d);
      walk(d);
    }
  };
  walk(name);
  return out;
}
// ---------------------------------------------------------------------------
// Bisect

/** Main's own history from `good` (exclusive) to `bad`, oldest first: one commit per merge the train landed. */
export function firstParentRange(git, good, bad) {
  const out = git(["rev-list", "--first-parent", "--reverse", `${good}..${bad}`]).split("\n").map((s) => s.trim()).filter(Boolean);
  return out;
}

/**
 * The first commit of `commits` (oldest first; the last is known red, the one
 * before the first known green) for which `isRed(sha)` holds: `git bisect
 * --first-parent`, without moving any checkout. `isRed` answering null is
 * `git bisect skip` (the step could not run there: a step it needs failed);
 * the nearest unskipped commit is probed instead. Returns { index, sha,
 * tested, skipped, candidates } where `tested` lists [sha, red] in the order
 * run and `candidates` the commits the first red is among: one, unless every
 * commit between the last green probe and `sha` was skipped.
 */
export function bisectFirstRed(commits, isRed) {
  if (commits.length === 0) throw new Error("bisect: nothing between last green and head");
  let lo = 0; // commits before lo are green
  let hi = commits.length - 1; // commits[hi] is red
  const tested = [];
  const skipped = new Set();
  const pick = () => {
    const mid = Math.floor((lo + hi) / 2);
    for (let d = 0; d <= hi - lo; d++) {
      for (const i of d ? [mid + d, mid - d] : [mid]) if (i >= lo && i < hi && !skipped.has(i)) return i;
    }
    return null;
  };
  while (lo < hi) {
    const mid = pick();
    if (mid === null) break;
    const red = isRed(commits[mid]);
    tested.push([commits[mid], red]);
    if (red === null) skipped.add(mid);
    else if (red) hi = mid;
    else lo = mid + 1;
  }
  return { index: hi, sha: commits[hi], tested, skipped: [...skipped].sort((a, b) => a - b).map((i) => commits[i]), candidates: commits.slice(lo, hi + 1) };
}

/** What a merge commit says about where it came from: the `waves/merges` root, branch, lane, item. */
export function culpritInfo(git, sha) {
  const message = git(["log", "-1", "--format=%B", sha]);
  const subject = message.split("\n")[0].trim();
  const author = git(["log", "-1", "--format=%an <%ae>", sha]).trim();
  const parents = git(["log", "-1", "--format=%P", sha]).trim().split(/\s+/).filter(Boolean);
  const info = { sha, subject, author, merge: parents.length > 1, seq: null, branch: null, lane: null, item: null, reviewed: null };
  const trailer = /^merge-train: lane ([A-C?])(?:, item (itm_[0-9A-Za-z]+))?, reviewed ([0-9a-f]+) \(#(\d+)\)\s*$/m.exec(message);
  if (trailer) {
    info.lane = trailer[1] === "?" ? null : trailer[1];
    info.item = trailer[2] || null;
    info.reviewed = trailer[3];
    info.seq = Number(trailer[4]);
  }
  const head = /^Merge branch '([^']+)'(?: \(#(\d+)\))?/.exec(subject);
  if (head) {
    info.branch = head[1];
    if (info.seq === null && head[2]) info.seq = Number(head[2]);
  } else if (info.seq === null) {
    const pr = /\(#(\d+)\)\s*$/.exec(subject);
    if (pr) info.seq = Number(pr[1]);
  }
  return info;
}

// ---------------------------------------------------------------------------
// Hosted workflows

/** `owner/name` of a GitHub remote's address (https or ssh); null for any other. */
export function githubRepo(url) {
  return /^(?:https:\/\/(?:[^/@]+@)?github\.com\/|(?:ssh:\/\/)?git@github\.com[:/])([\w.-]+\/[\w.-]+?)(?:\.git)?\/?$/.exec(String(url).trim())?.[1] || null;
}

/** The branch whose hosted runs are read: --main, a branch of --remote; for --hosted-repo, its `main`. */
const hostedMain = (opts) => (opts.hostedRepo ? "main" : opts.main);

/** Whose hosted workflows are watched, { repo, main }: --hosted-repo's, else the remote's; null for a remote not on GitHub. */
export function hostedTarget(opts, remoteUrl) {
  const repo = opts.hostedRepo || githubRepo(remoteUrl);
  return repo ? { repo, main: hostedMain(opts) } : null;
}

/**
 * Each tick's `hostedRuns` (makeHostedRuns of hostedTarget), or null when none
 * is watched. Settled at the first call git answers, with an address or with
 * "no such remote" (exit 2): until then the remote may well be on GitHub, so
 * that tick goes without and the next one asks again.
 */
export function hostedRunsFor(opts, { git, log = () => {}, make = makeHostedRuns }) {
  let settled;
  return () => {
    if (settled !== undefined) return settled;
    let url = null;
    try {
      if (!opts.hostedRepo) {
        const res = askGit(git, ["remote", "get-url", opts.remote]);
        if (res.code !== 0 && res.code !== 2) throw new Error(`git remote get-url ${opts.remote} failed: ${res.stderr.trim()}`);
        url = res.stdout;
      }
    } catch (err) {
      log(`hosted workflows not looked at this time, asked again at the next: ${err.message}`);
      return null;
    }
    const target = hostedTarget(opts, url);
    settled = target ? make({ ...target, sleep: sleepSync }) : null;
    if (!target) log(`${opts.remote} is not on GitHub: its hosted workflows are not watched (--hosted-repo names their repository)`);
    return settled;
  };
}

const HOSTED_RED = Object.freeze(["failure", "timed_out", "startup_failure"]);

/**
 * Cancelled for no other run: a job at its `timeout-minutes` ends its run so,
 * not as `timed_out`. Where another run took its place (the workflows'
 * `cancel-in-progress`), that one started before this one ended.
 */
function cancelledAlone(run, runs) {
  if (run.conclusion !== "cancelled") return false;
  const during = (at) => at >= run.run_started_at && at <= run.updated_at;
  return !runs.some((r) => r !== run && (during(r.created_at) || during(r.run_started_at)));
}

/**
 * What a workflow's runs (newest first, unfinished ones too) say: { red, run,
 * first, green }, `run` the newest that passed or failed and, when red, `first`
 * the oldest red one since `green`, the last that passed (null: none among
 * these). A first attempt not finished, or a run cancelled for another or
 * skipped, says nothing; none left: null. `red` is null when a newer `run` was
 * run again and has no answer yet (or was cancelled for another): GitHub no
 * longer shows how it ended before, so the runs behind it are not the newest.
 */
export function hostedVerdict(runs) {
  const isRed = (r) => HOSTED_RED.includes(r.conclusion) || cancelledAlone(r, runs);
  const says = (r) => r.status === "completed" && (r.conclusion === "success" || isRed(r));
  const newest = runs.find((r) => says(r) || r.run_attempt > 1);
  if (!newest) return null;
  if (!says(newest)) return { red: null, run: newest, first: null, green: null };
  const said = runs.filter(says);
  const at = said.findIndex((r) => r.conclusion === "success");
  if (at === 0) return { red: false, run: said[0], first: null, green: said[0] };
  return { red: true, run: said[0], first: said[at < 0 ? said.length - 1 : at - 1], green: at < 0 ? null : said[at] };
}

/**
 * Asks GitHub for a workflow's push runs on main: `(file) => { runs }` or
 * `{ error }`. Unfinished ones too: a run being run again is one, and asked
 * for finished runs alone GitHub leaves it out. With no login (the repository
 * is public, and no credential is on the box); a refusal is asked again, as
 * sandboxes leave by several addresses and the limit is each one's.
 */
export function makeHostedRuns({ repo, main, sleep = () => {}, tries = 4, fetchJson = curlJson }) {
  return (file) => {
    const url = `https://api.github.com/repos/${repo}/actions/workflows/${file}/runs?branch=${encodeURIComponent(main)}&event=push&per_page=20`;
    let error = null;
    for (let i = 0; i < tries; i++) {
      if (i) sleep(2000);
      const got = fetchJson(url);
      if (Array.isArray(got.json?.workflow_runs)) return { runs: got.json.workflow_runs };
      error = got.error || "an answer with no runs in it";
    }
    return { error };
  };
}

function curlJson(url) {
  const res = run("curl", ["-fsS", "--max-time", "20", "-H", "Accept: application/vnd.github+json", url], { timeoutMs: 30_000 });
  if (res.code !== 0) return { error: (res.stderr || String(res.error || `curl exit ${res.code}`)).trim() };
  try {
    return { json: JSON.parse(res.stdout) };
  } catch {
    return { error: "not JSON" };
  }
}

/** Step 2's look at the hosted workflows: files, follows and resolves their incidents in `incidents` (and the state). */
function watchHosted(opts, { board, state, incidents, summary, hostedRuns }) {
  summary.hosted = [];
  const main = hostedMain(opts);
  for (const file of HOSTED_WORKFLOWS) {
    const step = hostedStep(file);
    const slug = slugOf(step);
    const open = incidents[slug];
    const { runs, error } = hostedRuns(file);
    const verdict = runs ? hostedVerdict(runs) : null;
    if (!verdict) {
      summary.notes.push(`${file}: ${error ? `its runs on ${main} could not be read (${error})` : `no run on ${main} passed or failed lately`}: neither red nor green this tick`);
      continue;
    }
    const { red, run: last, first, green } = verdict;
    if (red === null) {
      summary.notes.push(`${file}: ${last.html_url} was run again and has not passed or failed yet: neither red nor green this tick`);
      continue;
    }
    const at = `\`${short(last.head_sha)}\` (${last.html_url})`;
    const cancelled = last.conclusion === "cancelled" ? "The newest run was cancelled with no later push to take its place: a job ran out of time (a test that hangs), or someone stopped it or started a run by hand." : "";
    if (!red && open) {
      resolveIncident(board, summary, open.seq, `\`${file}\` passes at ${at}`, { green: last.head_sha });
      delete incidents[slug];
    } else if (red && !open) {
      const seq = fileIncident(opts, board, summary, {
        severity: "p1",
        title: `\`${file}\` is red on ${main} at ${at}`,
        labels: { culprit: "unknown", red_head: last.head_sha, step, ...(green ? { last_green: green.head_sha } : {}) },
        lines: [
          `${green ? `It passed at \`${short(green.head_sha)}\` and first failed at` : "None of its latest runs passed; the oldest of them failed at"} \`${short(first.head_sha)}\` (${first.html_url}).${cancelled && ` ${cancelled}`}`,
          "It runs on GitHub's own runners alone, so nothing was run again, bisected or reverted here. Open the run: a failure of the runner's own is run again there, any other is fixed. This incident resolves when a run on a push passes.",
        ],
      });
      if (seq) incidents[slug] = { seq, kind: "hosted", culprit: last.head_sha, revert: null };
    } else if (red && open.culprit !== last.head_sha) {
      writeOrNote(summary, board.reply(open.seq, `**green-main-watch: still red** at ${at}.${cancelled && ` ${cancelled}`}`), `reply #${open.seq}`);
      incidents[slug] = { ...open, culprit: last.head_sha };
    }
    if (incidents[slug] !== open) mustWrite(state.write({ incidents }), "state");
    summary.hosted.push({ workflow: file, red, run: last.html_url, incident: (incidents[slug] || open)?.seq ?? null });
  }
}

// ---------------------------------------------------------------------------
// Revert

/**
 * A revert of `culprit` on `onto` with plumbing only: the three-way merge of
 * `onto` and the culprit's first parent over the culprit (`git revert -m 1`
 * for a merge). Returns { ok, commit, files } or { ok: false, conflicts };
 * throws when git fails or never answered: that is no conflict.
 */
export function makeRevert(git, culprit, onto, { why = "" } = {}) {
  const parent = revParse(git, `${culprit}^1`);
  if (!parent) return { ok: false, conflicts: [], reason: "the culprit has no parent" };
  const res = askGit(git, ["merge-tree", "--write-tree", "--name-only", "--no-messages", "--merge-base", culprit, onto, parent]);
  if (res.code !== 0 && res.code !== 1) throw new Error(`git merge-tree (revert ${culprit.slice(0, 10)}) failed: ${res.stderr.trim()}`);
  const lines = res.stdout.split("\n");
  const tree = lines[0].trim();
  if (res.code === 1) {
    const conflicts = [];
    for (const l of lines.slice(1)) {
      if (!l.trim()) break;
      if (!conflicts.includes(l.trim())) conflicts.push(l.trim());
    }
    return { ok: false, conflicts, reason: "the revert conflicts with main" };
  }
  if (tree === git(["rev-parse", `${onto}^{tree}`]).trim()) return { ok: false, conflicts: [], reason: "the culprit's changes are no longer on main" };
  const subject = git(["log", "-1", "--format=%s", culprit]).trim();
  const message = `Revert "${subject}"\n\nThis reverts commit ${culprit}.\n${why ? `\n${why.trim()}\n` : ""}`;
  const commit = commitTree(git, tree, [onto], message);
  const files = git(["diff", "--name-only", "--no-renames", onto, commit]).split("\n").map((s) => s.trim()).filter(Boolean);
  return { ok: true, commit, files };
}

/** The merge-train lane a change to `files` goes through (wiki table): the heaviest lane any file needs. */
export function laneOf(files) {
  let lane = "A";
  for (const f of files) {
    if (/^pill\/crates\/(hub|proto|record|sync|plugin|gateway|watchdog)\//.test(f)) return "C";
    if (/^(pill\/crates\/node\/|crates\/(harness|engine)\/|pill\/desktop\/|pill\/harnesses\/)/.test(f)) lane = "B";
    else if (lane === "A" && /^(pill\/crates\/|crates\/)/.test(f)) lane = "C"; // other crates: the careful lane
  }
  return lane;
}

// ---------------------------------------------------------------------------
// State
//
// Every store answers read() -> { last_green, last_checked, red_head,
// red_step, culprit, incident, incidents } where `incidents` maps a
// step's slug to its open incident { seq, kind, culprit, revert } (kind:
// regression | candidates | flaky | base-red | no-baseline | hosted; `hosted`
// is a workflow GitHub ran, its `culprit` the commit of the last red run told
// of, blamed for nothing and never mirrored; `candidates` is a
// regression not pinned to one commit, its `culprit` the first commit seen
// red: never reverted, never mirrored). On the board each is one
// label `inc.<slug>=<seq>|<kind>|<culprit>|<revert>`, inside the hub's limits
// (32 labels a post, 256 bytes a value, keys [a-z][a-z0-9_.-]{0,63}). The
// single `incident`/`red_step`/`culprit` keys mirror the first open
// incident for people and older readers.

export const INCIDENT_PREFIX = "inc.";
/**
 * At most this many open step incidents are kept. The state post's other
 * labels take 13 of the hub's 32 (6 lock labels: kind, lock, holder, run,
 * claimed_at, head; and the 7 STATE_KEYS), so 19 `inc.*` keys, one for each of
 * BUILTIN_STEPS but verify-cmd (which runs alone), leave none spare: another
 * step needs a label freed first (`app`'s two parts take npm test's one, so a
 * run of both with every other suite would want one more). One past it is not
 * kept, and would be filed again at every look.
 */
export const MAX_STEP_INCIDENTS = 19;

/** The default suite's step names (the parts of `app` are not in it, and end in a hash as a custom step does): their slugs are plain (and on live state posts already), and never collide with each other. */
export const BUILTIN_STEPS = Object.freeze([
  "pill/scripts: node tests",
  "rust: pill workspace nextest",
  "rust: pill-hub nextest",
  "rust: pill workspace doc tests",
  "rust: hub gateway end-to-end",
  "rust: hub with the real pill-node",
  "rust: stamped hub's User-Agent",
  "rust: pill-node workspace nextest",
  "rust: pill-node workspace doc tests",
  "rust: pill-node vault fill (Chrome)",
  "rust: Windows check and clippy (MSVC)",
  "e2e: build",
  E2E_BUILD_NODE,
  "client/app: boot gate (Chrome)",
  "client/app: npm test (Chrome)",
  "client/app: swipe-back (full Chrome)",
  "e2e: pill-e2e --fast (Chrome)",
  "verify-cmd",
  ...HOSTED_WORKFLOWS.map(hostedStep),
]);
const SLUG_MAX = 56;

function plainSlug(step) {
  const s = String(step).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  return /^[a-z]/.test(s) ? s : `s-${s}`;
}
const BUILTIN_SLUGS = new Set(BUILTIN_STEPS.map(plainSlug));

/**
 * A step's name as a board label key part: `rust: pill workspace nextest` ->
 * `rust-pill-workspace-nextest`. A built-in step, or a name that already is
 * its own slug, keeps it plain; any other name (sanitized, truncated, or
 * landing on a built-in's slug) ends in 6 hex of its hash, so two custom
 * `--step` names never share one incident.
 */
export function slugOf(step) {
  const name = String(step);
  const plain = plainSlug(name);
  if (BUILTIN_STEPS.includes(name) || (plain === name && plain.length <= SLUG_MAX && !BUILTIN_SLUGS.has(plain))) return plain.slice(0, SLUG_MAX).replace(/-+$/, "");
  const hash = createHash("sha256").update(name).digest("hex").slice(0, 6);
  return `${plain.slice(0, SLUG_MAX - 7).replace(/-+$/, "")}-${hash}`;
}

/** `seq|kind|culprit|revert`, and `|maybe-mended` after it on one that is (`maybeMended`). */
export function encodeIncident(i) {
  return [i.seq, i.kind, i.culprit || "", i.revert || "", ...(i.maybeMended ? ["maybe-mended"] : [])].join("|");
}

export function decodeIncident(value) {
  const [seq, kind, culprit, revert, mended] = String(value).split("|");
  const n = Number(seq);
  if (!Number.isFinite(n) || n <= 0 || !kind) return null;
  return { seq: n, kind, culprit: culprit || null, revert: revert || null, ...(mended === "maybe-mended" ? { maybeMended: true } : {}) };
}

function stateOf(get, incidents) {
  const out = {};
  for (const k of STATE_KEYS) out[k] = get(k) ?? null;
  out.incidents = incidents;
  return out;
}

/** State on the board: labels of the state post, the `lock` label taken by CAS like the train's lane locks. */
export class BoardState {
  constructor(board, seq, holder, { breakStaleMs = null, reclaimOwn = false, retries = 0, waitMs = 0, sleep, now = Date.now } = {}) {
    Object.assign(this, { board, seq, holder, breakStaleMs, reclaimOwn, retries, waitMs, sleep, now, runId: null });
  }
  acquire(run) {
    const res = acquireLock(this.board, this.seq, this.holder, { run, retries: this.retries, waitMs: this.waitMs, sleep: this.sleep, breakStaleMs: this.breakStaleMs, reclaimOwn: this.reclaimOwn, now: this.now });
    if (res.ok) this.runId = res.run;
    return res;
  }
  /** Still alive: `claimed_at` to now, by CAS on this run's claim. */
  heartbeat() {
    return this.board.label(this.seq, { if: { lock: "claimed", holder: this.holder, run: this.runId }, set: { claimed_at: String(this.now()) } });
  }
  #labels() {
    const labels = this.board.readMessage(this.seq)?.labels;
    if (!labels) throw new Error(`state post #${this.seq} was not found`);
    return labels;
  }
  read() {
    const labels = this.#labels();
    const incidents = {};
    for (const [k, v] of Object.entries(labels)) {
      if (!k.startsWith(INCIDENT_PREFIX)) continue;
      const i = decodeIncident(v);
      if (i) incidents[k.slice(INCIDENT_PREFIX.length)] = i;
    }
    return stateOf((k) => labels[k], incidents);
  }
  /** Sets or clears state keys; `incidents` (a whole map) replaces the `inc.*` labels. Fenced on this run's claim. */
  write(fields) {
    const set = {};
    const unset = [];
    for (const [k, v] of Object.entries(fields)) {
      if (k === "incidents") continue;
      if (!STATE_KEYS.includes(k)) throw new Error(`state: unknown key ${k}`);
      if (v === null || v === undefined || v === "") unset.push(k);
      else set[k] = String(v);
    }
    if (fields.incidents) {
      unset.push("revert"); // one more mirror, up to when its label was wanted for an incident: a live state post may still have it
      const want = Object.entries(fields.incidents).slice(0, MAX_STEP_INCIDENTS);
      for (const k of Object.keys(this.#labels())) if (k.startsWith(INCIDENT_PREFIX) && !want.some(([slug]) => `${INCIDENT_PREFIX}${slug}` === k)) unset.push(k);
      for (const [slug, i] of want) set[`${INCIDENT_PREFIX}${slug}`] = encodeIncident(i);
    }
    return this.board.label(this.seq, { if: { lock: "claimed", holder: this.holder, run: this.runId }, set, unset });
  }
  release(head) {
    return releaseLock(this.board, this.seq, this.holder, head, this.runId);
  }
}

/**
 * State in a JSON file, with a lock file beside it (O_EXCL; a dead holder's
 * lock goes after `breakStaleMs`, or with `reclaimOwn` a dead run of this
 * holder's). Heartbeats and writes are fenced: refused once the lock file no
 * longer names this holder and run.
 */
export class FileState {
  constructor(file, holder, { breakStaleMs = null, reclaimOwn = false, now = Date.now } = {}) {
    Object.assign(this, { file, holder, breakStaleMs, reclaimOwn, now, lockFile: `${file}.lock`, runId: null });
  }
  #held() {
    try {
      return JSON.parse(readFileSync(this.lockFile, "utf8"));
    } catch {
      return {};
    }
  }
  #mine() {
    const held = this.#held();
    return !!this.runId && held.holder === this.holder && held.run === this.runId;
  }
  #replace(path, text) {
    const tmp = `${path}.tmp-${process.pid}-${this.runId || "none"}`;
    writeFileSync(tmp, text);
    renameSync(tmp, path);
  }
  heartbeat() {
    if (!this.#mine()) return { ok: false, error: "lock lost" };
    this.#replace(this.lockFile, JSON.stringify({ holder: this.holder, run: this.runId, claimed_at: this.now() }));
    return { ok: true };
  }
  acquire(run) {
    mkdirSync(dirname(resolve(this.file)), { recursive: true });
    for (let attempt = 0; attempt < 2; attempt++) {
      try {
        const fd = openSync(this.lockFile, "wx");
        writeFileSync(fd, JSON.stringify({ holder: this.holder, run, claimed_at: this.now() }));
        closeSync(fd);
        this.runId = run;
        return { ok: true, run };
      } catch (err) {
        if (err.code !== "EEXIST") throw err;
        const held = this.#held();
        const stale = this.breakStaleMs !== null && Number.isFinite(held.claimed_at) && this.now() - held.claimed_at > this.breakStaleMs;
        if (attempt === 0 && (stale || (this.reclaimOwn && held.holder === this.holder && held.run && held.run !== run))) {
          rmSync(this.lockFile, { force: true });
          continue;
        }
        return { ok: false, run, holder: held.holder || null, lockRun: held.run || null };
      }
    }
    return { ok: false, run };
  }
  read() {
    let data = {};
    try {
      data = JSON.parse(readFileSync(this.file, "utf8"));
    } catch {}
    const incidents = {};
    for (const [slug, i] of Object.entries(data.incidents || {})) if (i && Number(i.seq) > 0) incidents[slug] = { seq: Number(i.seq), kind: i.kind, culprit: i.culprit || null, revert: i.revert || null, ...(i.maybeMended ? { maybeMended: true } : {}) };
    return stateOf((k) => data[k], incidents);
  }
  write(fields) {
    if (!this.#mine()) return { ok: false, error: "lock lost" };
    const data = this.read();
    for (const [k, v] of Object.entries(fields)) {
      if (k === "incidents") {
        data.incidents = Object.fromEntries(Object.entries(v || {}).slice(0, MAX_STEP_INCIDENTS));
        continue;
      }
      if (!STATE_KEYS.includes(k)) throw new Error(`state: unknown key ${k}`);
      data[k] = v === undefined || v === null || v === "" ? null : String(v);
    }
    this.#replace(this.file, `${JSON.stringify(data, null, 2)}\n`);
    return { ok: true };
  }
  release() {
    if (this.#mine()) rmSync(this.lockFile, { force: true });
    return { ok: true };
  }
}

/** State that only remembers in memory: a dry run, or a first look with no state yet. */
export class MemoryState {
  constructor(initial = {}) {
    this.data = { incidents: { ...(initial.incidents || {}) } };
    for (const k of STATE_KEYS) this.data[k] = initial[k] ?? null;
  }
  acquire(run) {
    return { ok: true, run };
  }
  heartbeat() {
    return { ok: true };
  }
  read() {
    return { ...this.data, incidents: { ...this.data.incidents } };
  }
  write(fields) {
    for (const [k, v] of Object.entries(fields)) this.data[k] = k === "incidents" ? { ...v } : v === undefined || v === "" ? null : v;
    return { ok: true };
  }
  release() {
    return { ok: true };
  }
}

// ---------------------------------------------------------------------------
// Board

/** `pill-hub board post|reply|label|read --json`, as the merge train's CliBoard. */
export class HubBoard {
  constructor({ bin = process.env.PILL_HUB_BIN || "pill-hub", token = process.env.PILL_THREAD_TOKEN, project = process.env.PILL_PROJECT } = {}) {
    Object.assign(this, { bin, token, project });
  }
  call(args) {
    const extra = [];
    if (this.project) extra.push("--project", this.project);
    extra.push("--json");
    if (this.token) extra.push("--as-thread", this.token);
    const res = run(this.bin, ["board", ...args, ...extra], { timeoutMs: 60_000 });
    let answer = null;
    try {
      answer = JSON.parse(res.stdout.trim().split("\n").filter(Boolean).pop() || "null");
    } catch {}
    if (!answer) return { ok: false, error: (res.stderr || res.stdout || String(res.error || "no answer")).trim() };
    return answer;
  }
  readMessage(seq) {
    const answer = this.call(["read", String(seq), "--view", "full", "--limit", "1"]);
    if (answer.ok === false) throw new Error(`board read #${seq}: ${errorText(answer)}`);
    return messagesOf(answer).find((m) => m.seq === seq) || null;
  }
  label(seq, { if: cond = {}, ifUnset = [], set = {}, unset = [] }) {
    const args = ["label", String(seq)];
    for (const [k, v] of Object.entries(set)) args.push("--set", `${k}=${v}`);
    for (const k of unset) args.push("--unset", k);
    for (const [k, v] of Object.entries(cond)) args.push("--if", `${k}=${v}`);
    for (const k of ifUnset) args.push("--if-unset", k);
    return okOf(this.call(args));
  }
  /** A post the hub took but whose seq cannot be read is a failed post: nothing could ever resolve or dedupe it. */
  post(channel, body, labels = {}) {
    const args = ["post", channel, body];
    for (const [k, v] of Object.entries(labels)) args.push("--label", `${k}=${v}`);
    const answer = this.call(args);
    if (answer.ok !== true) return { ok: false, error: errorText(answer) };
    const seq = seqOf(answer);
    return seq === null ? { ok: false, error: "board.post returned no seq" } : { ok: true, seq };
  }
  reply(seq, body) {
    return okOf(this.call(["reply", String(seq), body]));
  }
}

function okOf(answer) {
  return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
}

/** The new message's seq in a `board.post` answer: the hub's `{ok, result: {output: {board: {seq}}}}` first. */
export function seqOf(answer) {
  const seen = [answer?.result?.output?.board?.seq, answer?.result?.seq, answer?.result?.message?.seq, answer?.seq, answer?.result?.root?.seq];
  for (const s of seen) if (typeof s === "number") return s;
  return messagesOf(answer)[0]?.seq ?? null;
}

function errorText(answer) {
  const e = answer?.error ?? answer?.rejected ?? answer;
  if (typeof e === "string") return e;
  const why = e?.reason || e?.message;
  if (why) return e.code ? `${e.code}: ${why}` : why;
  return JSON.stringify(e).slice(0, 400);
}

/** A board that writes nothing and remembers what it would have written: --dry-run. Posts get no seq. */
export class DryBoard {
  constructor(inner = null) {
    this.inner = inner;
    this.writes = [];
    this.dry = true;
  }
  readMessage(seq) {
    return this.inner ? this.inner.readMessage(seq) : null;
  }
  label(seq, change) {
    this.writes.push({ label: seq, ...change });
    return { ok: true };
  }
  post(channel, body, labels) {
    this.writes.push({ post: channel, body, labels });
    return { ok: true, seq: null };
  }
  reply(seq, body) {
    this.writes.push({ reply: seq, body });
    return { ok: true };
  }
}

// ---------------------------------------------------------------------------
// One tick

const short = (sha) => (sha ? sha.slice(0, 10) : "?");

function tail(text, lines = LOG_TAIL_LINES) {
  return String(text || "").trimEnd().split("\n").slice(-lines).join("\n");
}

/** A verify answer's failures, from `failures` or (a single-step verifier) `failed`. */
function failuresOf(r) {
  if (r.ok) return [];
  if (Array.isArray(r.failures) && r.failures.length) return r.failures;
  return [{ step: r.failed || "check", tail: r.tail, code: r.code, signal: r.signal, timedOut: r.timedOut, infra: !!r.infra, logFile: r.logFile }];
}

const STATUS_RANK = ["red", "flaky", "base-red", "no-baseline-red", "infra-error", "still-red"];

/**
 * One look at main. `deps`: { git, board, state, verify, hostedRuns?, log?,
 * sleep? } (`hostedRuns`: makeHostedRuns'; without it none is looked at).
 * Every step of the suite is judged on its own: a step that passes resolves
 * its open incident; a step red with one open says so once per head; a step
 * newly red is checked on the last green, bisected and filed. `last_green`
 * moves to head only when every step passed.
 * Returns a summary { status, head, last_green, results[], boardWriteFailed, ... }.
 * `status` (the worst step's): lock-busy, idle, seeded, green, recovered,
 * still-red, red (a culprit found), flaky, base-red, no-baseline-red,
 * infra-error.
 */
export function runTick(opts, deps) {
  const { git, board, state, verify } = deps;
  const log = deps.log || (() => {});
  const sleep = deps.sleep || (() => {});
  const runId = opts.runId || newRunId();
  const summary = { status: null, head: null, last_green: null, results: [], writes: [], notes: [], boardWriteFailed: false };
  const got = state.acquire(runId);
  if (!got.ok) return { ...summary, status: "lock-busy", lockHolder: got.holder || null };
  let head = null;
  try {
    const fetched = git.try(["fetch", "--no-tags", "--quiet", opts.remote, `+refs/heads/${opts.main}:refs/remotes/${opts.remote}/${opts.main}`], { timeoutMs: opts.gitTimeoutMs });
    if (fetched.code !== 0) throw new Error(`git fetch ${opts.remote} ${opts.main} failed: ${fetched.stderr.trim()}`);
    head = revParse(git, `refs/remotes/${opts.remote}/${opts.main}`);
    if (!head) throw new Error(`${opts.remote}/${opts.main} was not found`);
    summary.head = head;
    const st = state.read();
    const incidents = { ...(st.incidents || {}) };
    if (deps.hostedRuns) watchHosted(opts, { board, state, incidents, summary, hostedRuns: deps.hostedRuns });
    const valid = (sha, what) => {
      if (!sha) return null;
      if (!revParse(git, sha)) {
        summary.notes.push(`${what} ${short(sha)} is not in this clone (history rewritten?): not used`);
        return null;
      }
      if (!isAncestor(git, sha, head)) {
        summary.notes.push(`${what} ${short(sha)} is not on main's history (force-pushed?): not used`);
        return null;
      }
      return revParse(git, sha);
    };
    let lastGreen = valid(st.last_green, "last green");
    let seeded = false;
    if (!lastGreen && opts.lastGreen) {
      lastGreen = valid(opts.lastGreen, "--last-green");
      if (!lastGreen && !revParse(git, opts.lastGreen)) throw new Error(`--last-green ${opts.lastGreen} was not found`);
      if (lastGreen) {
        seeded = true;
        summary.notes.push(`seeded last green from --last-green ${short(lastGreen)}`);
      }
    }
    summary.last_green = lastGreen;
    if (lastGreen === head) {
      if (seeded) mustWrite(state.write({ last_green: lastGreen }), "state");
      summary.status = "idle";
      return summary;
    }
    // A baseline now known for a step filed with none: bisect it, whatever was seen at this head before;
    // once per baseline and head (the step may be skipped behind a red one there, and stay unjudged).
    const rebisectKey = lastGreen ? `${lastGreen}..${head}` : null;
    const rebisect = !!lastGreen && Object.values(incidents).some((i) => i.kind === "no-baseline") && st.rebisect_at !== rebisectKey;
    if (!rebisect && st.last_checked === head && st.red_head === head) {
      summary.status = "still-red";
      summary.notes.push(`head ${short(head)} was checked already (red at ${st.red_step})`);
      return summary;
    }
    const seenHead = st.last_checked === head;

    const beat = () => {
      const res = state.heartbeat?.();
      if (res && res.ok === false) throw new Error(`state lock lost (heartbeat refused: ${res.error}); another watcher took it`);
    };
    const killedTwice = new Set(); // on one commit, head or below, this tick
    /**
     * One step on one commit; killed twice (it, or one it needs) is TickAbort (infra), nobody blamed. One it only
     * uses killed twice did not pass, no more: the step runs without it, as on head. Killed twice on any commit
     * this tick, that one gets one try from then on, or every probe would wait for two timeouts.
     */
    const check = (args) => {
      const needed = needsOf(plannedSteps, args.onlyStep);
      const pastKilled = [...needsOf(plannedSteps, args.onlyStep, { uses: true })].some((d) => !needed.has(d) && killedTwice.has(d));
      let r = verify({ lastGreen, beat, pastKilled, ...args });
      beat();
      if (!r.ok && r.infra) {
        log(`verify ${short(args.tip)}: ${r.failed} was killed (${r.timedOut ? "timed out" : r.signal || `exit ${r.code}`}); once more`);
        const first = r.failed;
        r = verify({ lastGreen, beat, pastKilled: true, ...args });
        if (failuresOf(r).some((x) => x.step === first && x.infra)) killedTwice.add(first);
        beat(); // still ours before anything is acted on: a watcher that lost its claim posts nothing
      }
      if (!r.ok && r.infra) throw new TickAbort("infra-error", { step: r.failed, tail: r.tail, logFile: r.logFile, tip: args.tip });
      return r;
    };
    const persist = (extra = {}) => mustWrite(state.write({ ...legacyOf(incidents, planned), incidents, ...extra }), "state");

    log(`main ${short(head)}: full suite (last green ${short(lastGreen) || "none"})`);
    const full = verify({ tip: head, lastGreen, beat });
    beat();
    const planned = (full.steps || []).map((s) => s.name);
    const plannedSteps = full.steps || [];
    summary.steps = planned;
    // A step killed on head runs once more, with the steps skipped behind it (and no red step), in one run;
    // killed again it is neither red nor green this tick. A step its retry skips stays unknown.
    const fullFailures = failuresOf(full);
    const failures = fullFailures.filter((f) => !f.infra);
    const killed = fullFailures.filter((f) => f.infra).map((f) => f.step);
    const infra = [];
    let skipped = [...(full.skipped || [])];
    // What did not pass in the run that judged a step: the full suite, or the retry for the steps run again.
    const didNotPass = (r) => new Set([...failuresOf(r).map((f) => f.step), ...(r.skipped || [])]);
    const onFull = didNotPass(full);
    let notPassedWith = () => onFull;
    if (killed.length) {
      const redOnFull = new Set(failures.map((f) => f.step));
      const behind = skipped.filter((name) => {
        const after = needsOf(plannedSteps, name, { uses: true });
        return killed.some((k) => after.has(k)) && ![...needsOf(plannedSteps, name)].some((d) => redOnFull.has(d));
      });
      const retry = [...killed, ...behind];
      log(`verify ${short(head)}: ${killed.join(", ")} killed; once more${behind.length ? `, with ${behind.join(", ")}` : ""}`);
      const again = verify({ tip: head, onlySteps: retry, lastGreen, beat });
      beat();
      const againFailures = failuresOf(again);
      const againSkipped = new Set(again.skipped || []);
      const onRetry = didNotPass(again);
      notPassedWith = (name) => (retry.includes(name) ? onRetry : onFull);
      skipped = skipped.filter((name) => !behind.includes(name));
      for (const name of retry) {
        const fa = againFailures.find((x) => x.step === name);
        if (fa?.infra) {
          infra.push({ step: name, tail: fa.tail, logFile: fa.logFile });
          killedTwice.add(name);
        } else if (fa) failures.push(fa);
        else if (againSkipped.has(name)) skipped.push(name);
      }
      // A step that passed on the full suite and failed on the retry (a need of a killed step): not judged this tick.
      // One red on the full suite already (a step only used by those run again) is judged by that.
      for (const fa of againFailures) {
        if (retry.includes(fa.step) || redOnFull.has(fa.step) || infra.some((i) => i.step === fa.step)) continue;
        infra.push({ step: fa.step, tail: fa.tail, logFile: fa.logFile });
        summary.notes.push(`\`${fa.step}\` passed on the full suite and ${fa.infra ? "was killed" : "failed"} when run again under ${killed.join(", ")}: neither red nor green this tick`);
      }
      const order = (name) => planned.indexOf(name) + 1 || 1e9;
      failures.sort((a, b) => order(a.step) - order(b.step));
      skipped.sort((a, b) => order(a) - order(b));
    }
    const unknown = new Set([...skipped, ...infra.map((i) => i.step)]);
    const redSteps = new Set(failures.map((f) => f.step));
    const allGreen = failures.length === 0 && unknown.size === 0;
    if (lastGreen && seeded) summary.notes.push("the seeded last green is kept even if this tick is red");
    for (const i of infra) summary.results.push({ step: i.step, outcome: "infra-error", tail: i.tail });
    for (const s of skipped) summary.results.push({ step: s, outcome: "skipped" });

    // A step that passed while one it uses did not: the tests that want that one skipped, so it resolves nothing.
    const partly = new Set();
    for (const { name, uses = [] } of plannedSteps) {
      const without = uses.filter((d) => notPassedWith(name).has(d));
      if (!without.length || redSteps.has(name) || unknown.has(name)) continue;
      partly.add(name);
      const inc = incidents[slugOf(name)];
      summary.notes.push(`\`${name}\` passed, but \`${without.join("`, `")}\` did not, so its tests that want that were skipped${inc ? `: #${inc.seq} stays open` : ""}`);
    }

    // Steps that passed (or are no longer in the suite) resolve their own incidents now.
    const plannedSlugs = new Map(planned.map((n) => [slugOf(n), n]));
    for (const [slug, inc] of Object.entries(incidents)) {
      if (inc.kind === "hosted") continue; // watchHosted's, whatever passed here
      const name = plannedSlugs.get(slug);
      const gone = planned.length > 0 && !name;
      const passed = name && !redSteps.has(name) && !unknown.has(name) && !partly.has(name);
      if (!(allGreen || passed || gone)) continue;
      const why = gone ? "its step is no longer in the suite" : `\`${name || slug}\` passes at \`${short(head)}\``;
      resolveIncident(board, summary, inc.seq, why, { green: head });
      delete incidents[slug];
      summary.resolved = [...(summary.resolved || []), inc.seq];
      summary.results.push({ step: name || slug, outcome: "resolved", incident: inc.seq });
    }

    if (allGreen) {
      persist({ last_green: head, last_checked: head, red_head: null, rebisect_at: null });
      summary.status = !lastGreen ? "seeded" : summary.resolved?.length ? "recovered" : "green";
      summary.last_green = head;
      return summary;
    }
    const base = { last_checked: head, ...(seeded ? { last_green: lastGreen } : {}) };
    persist(base);

    const reverts = new Map(); // culprit -> revert outcome, one per culprit
    const repliedRoots = new Map(); // a merge's root to whether all it was told may be mended already
    const culprits = []; // found this tick, in order: probed first for a later red step
    const incidentOf = new Map(); // culprit -> the incident that named it first
    for (const f of failures) {
      const slug = slugOf(f.step);
      const open = incidents[slug];
      if (open && !(open.kind === "no-baseline" && lastGreen)) {
        if (!seenHead) writeOrNote(summary, board.reply(open.seq, `**green-main-watch: still red** at \`${short(head)}\` on \`${f.step}\` (${stillRedWhy(open)}).`), `reply #${open.seq}`);
        summary.results.push({ step: f.step, outcome: "still-red", incident: open.seq, culprit: namedCulprit(open) });
        continue;
      }
      let res;
      try {
        const without = (plannedSteps.find((s) => s.name === f.step)?.uses || []).filter((d) => notPassedWith(f.step).has(d));
        res = judgeStep(opts, { git, board, lastGreen, head, f, without, check, log, sleep, summary, deps, reverts, repliedRoots, culprits, incidentOf });
      } catch (err) {
        if (!(err instanceof TickAbort)) throw err;
        summary.results.push({ step: f.step, outcome: "infra-error", tail: err.detail.tail });
        infra.push({ step: f.step });
        continue;
      }
      summary.results.push(res.result);
      const c = res.result.outcome === "red" && !res.result.bisect?.candidates ? res.result.culprit : null;
      if (c && !culprits.includes(c)) culprits.push(c);
      if (c && res.incident && !incidentOf.has(c)) incidentOf.set(c, res.incident.seq);
      if (!res.incident) continue; // the post failed: nothing recorded, the next tick files it again
      if (open) supersede(board, summary, open, res.incident.seq);
      incidents[slug] = res.incident;
      persist(base);
    }

    // The worst outcome names the tick; red_head only once every red step is on record and every skipped
    // step sits behind a step that is red (one behind a killed or unsettled step was never judged).
    const outcomes = summary.results.map((r) => r.outcome);
    summary.status = STATUS_RANK.find((s) => outcomes.includes(s)) || (failures.length ? "still-red" : "infra-error");
    const first = failures[0];
    if (first) {
      summary.step = first.step;
      summary.tail = first.tail;
      summary.logFile = first.logFile;
    }
    const firstNew = summary.results.find((r) => r.incident && r.outcome !== "still-red" && r.outcome !== "resolved");
    if (firstNew) summary.incident = firstNew.incident;
    else if (summary.results.find((r) => r.outcome === "still-red")) summary.incident = summary.results.find((r) => r.outcome === "still-red").incident;
    const reg = summary.results.find((r) => r.outcome === "red");
    if (reg) {
      summary.culprit = reg.culprit;
      summary.culpritInfo = reg.culpritInfo;
      summary.bisect = reg.bisect;
      summary.revert = reg.revert;
    } else {
      const other = summary.results.find((r) => r.culprit);
      if (other) summary.culprit = other.culprit;
    }
    const unjudged = skipped.filter((name) => ![...needsOf(plannedSteps, name)].some((d) => redSteps.has(d)));
    if (unjudged.length) summary.notes.push(`not judged this tick (skipped behind a step that is not red): ${unjudged.join(", ")}`);
    const recorded = !summary.boardWriteFailed && infra.length === 0 && unjudged.length === 0;
    const noBaselineLeft = Object.values(incidents).some((i) => i.kind === "no-baseline");
    persist({ ...base, red_head: recorded ? head : null, rebisect_at: recorded && lastGreen && noBaselineLeft ? rebisectKey : null });
    return summary;
  } catch (err) {
    if (err instanceof TickAbort) {
      summary.status = err.status;
      summary.abort = { ...err.detail };
      if (head) state.write({ last_checked: head });
      return summary;
    }
    throw err;
  } finally {
    const rel = state.release(head);
    if (rel && rel.ok === false) summary.notes.push(`state lock release failed: ${rel.error}`);
  }
}

/** The single legacy keys, from the first open incident (suite order): a culprit only where there is one. */
export function legacyOf(incidents, planned = []) {
  const order = planned.map(slugOf);
  const slugs = Object.keys(incidents).filter((s) => incidents[s].kind !== "hosted").sort((a, b) => (order.indexOf(a) + 1 || 1e9) - (order.indexOf(b) + 1 || 1e9));
  const slug = slugs[0];
  if (!slug) return { incident: null, red_step: null, culprit: null };
  const i = incidents[slug];
  const name = planned.find((n) => slugOf(n) === slug) || slug;
  return { incident: i.seq, red_step: name, culprit: namedCulprit(i) };
}

/** The culprit an incident names for sure (a regression, or a flaky bisect): an unpinned `candidates` one names none. */
function namedCulprit(i) {
  return i.kind === "regression" || i.kind === "flaky" ? i.culprit || null : null;
}

function stillRedWhy(i) {
  switch (i.kind) {
    case "regression":
      return `culprit \`${short(i.culprit)}\`${i.revert ? `, revert \`${short(i.revert)}\` not on main yet` : ", not reverted yet"}${i.maybeMended ? "; it may be mended already, and what is red on head another commit's (see the incident)" : ""}`;
    case "candidates":
      return `culprit not pinned to one commit (first seen red on \`${short(i.culprit)}\`): nothing reverted, find it by hand`;
    case "flaky":
      return `flaky: the bisected \`${short(i.culprit)}\` passed when run again`;
    case "base-red":
      return "red on the last green too: not a commit";
    case "no-baseline":
      return "no green commit known to bisect from";
    default:
      return i.kind;
  }
}

function resolveIncident(board, summary, seq, why, labels) {
  writeOrNote(summary, board.reply(seq, `**green-main-watch: resolved**: ${why}.`), `reply #${seq}`);
  writeOrNote(summary, board.label(seq, { if: { status: "open" }, set: { status: "resolved", ...labels } }), `label #${seq}`);
}

function supersede(board, summary, old, by) {
  writeOrNote(summary, board.reply(old.seq, `**green-main-watch: superseded** by #${by} (bisected now that a green commit is known).`), `reply #${old.seq}`);
  writeOrNote(summary, board.label(old.seq, { if: { status: "open" }, set: { status: "superseded", superseded_by: String(by) } }), `label #${old.seq}`);
}

/**
 * A newly red step: no baseline, red on the last green too, flaky, or a
 * regression with its culprit (and revert). Files its incident. `without`: the
 * steps it only uses that had not passed either in the run that saw it red on head.
 * Returns { result, incident: { seq, kind, culprit, revert, maybeMended? } | null }.
 */
function judgeStep(opts, { git, board, lastGreen, head, f, without = [], check, log, sleep, summary, deps, reverts, repliedRoots, culprits = [], incidentOf = new Map() }) {
  const step = f.step;
  const filed = (kind, seq, culprit = null, revert = null, more = {}) => (seq ? { seq, kind, culprit, revert, ...more } : null);
  if (!lastGreen) {
    const seq = fileIncident(opts, board, summary, {
      severity: "p0",
      title: `main is red at \`${short(head)}\` on \`${step}\`, and no green commit is known to bisect from`,
      labels: { culprit: "unknown", red_head: head, step },
      lines: ["Seed one with `--last-green <sha>` (a commit known green on the full suite): the next tick bisects from it."],
      tail: f.tail,
      logFile: f.logFile,
    });
    return { result: { step, outcome: "no-baseline-red", incident: seq }, incident: filed("no-baseline", seq, "unknown") };
  }
  // Main is never assumed green: the last green runs the failing step again before anyone is blamed.
  // (Passing there without a step it only uses, it is not red there: the bisect says what it can.)
  const baseRun = check({ tip: lastGreen, onlyStep: step });
  if (!baseRun.ok && !(onlyUsed(baseRun, step) && !stepRedIn(baseRun, step))) {
    const seq = fileIncident(opts, board, summary, {
      severity: "p1",
      title: `\`${step}\` is red on main's head \`${short(head)}\` and on the last green \`${short(lastGreen)}\` too: a flaky test or a change on the box, not a commit`,
      labels: { culprit: "none", last_green: lastGreen, red_head: head, step },
      lines: ["Nothing bisected, nothing reverted. Fix the test or the runner image; this incident resolves when the step passes."],
      tail: baseRun.tail || f.tail,
      logFile: baseRun.logFile || f.logFile,
    });
    return { result: { step, outcome: "base-red", incident: seq }, incident: filed("base-red", seq) };
  }
  const commits = firstParentRange(git, lastGreen, head);
  log(`bisect: ${commits.length} first-parent commits ${short(lastGreen)}..${short(head)} on ${step}`);
  // Each commit's verdict on this step: red, green, or null (`git bisect skip`: a step it needs failed there, or
  // it passed without one it uses that the red on head had; red without that one too, such a pass is a green).
  const runs = new Map([[head, f]]);
  const redWithout = (sha) => (sha === head ? without : usesNotPassed(runs.get(sha), step));
  const verdicts = new Map([[head, true], [lastGreen, false]]);
  const tested = [];
  const probe = (sha) => {
    if (verdicts.has(sha)) return verdicts.get(sha);
    const r = check({ tip: sha, onlyStep: step });
    const v = passedLike(r, step, without) ? false : stepRedIn(r, step) ? true : null;
    if (v === null) log(`bisect ${short(sha)}: \`${r.failed}\` (${onlyUsed(r, step) ? "used" : "needed"} by ${step}) failed there: skipped`);
    runs.set(sha, r);
    verdicts.set(sha, v);
    tested.push([sha, v]);
    return v;
  };
  // A culprit this tick already found for another step: it and its parent first, before a whole bisect.
  let found = null;
  for (const known of culprits) {
    const index = commits.indexOf(known);
    if (index < 0) continue;
    const parent = index > 0 ? commits[index - 1] : lastGreen;
    if (probe(known) === true && probe(parent) === false) {
      found = { index, sha: known, candidates: [known], skipped: [], known: true };
      log(`bisect: ${short(known)} (already a culprit this tick) is red on ${step} and its parent green`);
      break;
    }
  }
  if (!found) found = bisectFirstRed(commits, probe);
  const culprit = found.sha;
  const red = runs.get(culprit);
  // Only a pass like the culprit's own red run clears a commit before it: that run may have had a step the red on
  // head did not (or the other way round). So its candidates go back to the nearest such pass, or the last green.
  let from = found.index;
  while (from > 0 && !(runs.has(commits[from - 1]) && passedLike(runs.get(commits[from - 1]), step, redWithout(culprit)))) from--;
  found.candidates = commits.slice(from, found.index + 1);
  // Red on head with a step the culprit's red run was without: the tests that want that one may be red on head for
  // another commit, one the bisect skipped or one after the culprit. Said on the incident, the culprit named all the same.
  const headHad = redWithout(culprit).filter((d) => !without.includes(d));
  const cleared = commits.findLastIndex((sha, i) => i < found.index && verdicts.get(sha) === false); // passed there with all head had
  const also = headHad.length ? found.skipped.filter((sha) => commits.indexOf(sha) > cleared && !found.candidates.includes(sha)) : [];
  const alsoLabel = also.length ? { also_candidates: also.map(short).join(",").slice(0, 250) } : {};
  const ticked = (shas) => shas.map((sha) => `\`${short(sha)}\``).join(", ");
  const names = (steps) => `\`${steps.join("`, `")}\``;
  const alsoLines = headHad.length
    ? [`\`${step}\` was red on head with ${names(headHad)} passing, but at \`${short(culprit)}\` without: its tests that want ${names(headHad)} were skipped there, so what is red on head may be another commit's. Also candidates: ${also.length ? `${ticked(also)} (skipped by the bisect, not cleared), and ` : ""}any commit after \`${short(culprit)}\`.`]
    : [];
  // Once more on the culprit: red twice is a regression, green the second time is a flake. A step it
  // needs failing on the confirm run settles nothing (the step never ran): once more again, and still
  // unsettled the culprit is not pinned (filed with its candidates, never reverted).
  let again = check({ tip: culprit, onlyStep: step });
  let confirms = 1;
  const unsettled = () => !stepRedIn(again, step) && !passedLike(again, step, redWithout(culprit));
  if (unsettled()) {
    log(`confirm ${short(culprit)}: \`${needOf(again)}\` (${onlyUsed(again, step) ? "used" : "needed"} by ${step}) failed there; once more`);
    again = check({ tip: culprit, onlyStep: step });
    confirms++;
  }
  const unconfirmed = unsettled();
  const need = unconfirmed ? needOf(again) : null;
  const needs = unconfirmed && onlyUsed(again, step) ? "uses" : "needs";
  const unsure = found.candidates.length > 1 || unconfirmed;
  const info = culpritInfo(git, culprit);
  const bisect = { range: commits.length, tested: tested.map(([sha, r]) => ({ sha, red: r })), ...(found.known ? { known: true } : {}), ...(found.skipped.length ? { skipped: found.skipped } : {}), ...(unsure ? { candidates: found.candidates } : {}), ...(also.length ? { also } : {}), ...(unconfirmed ? { unconfirmed: true } : {}) };
  const skippedText = found.skipped.length ? `, ${found.skipped.length} skipped (a step \`${step}\` needs or uses failed there)` : "";
  const runsText = `${tested.length} bisect probe${tested.length === 1 ? "" : "s"}${found.known ? " (a culprit already found this tick, and its parent)" : ""}${skippedText} + ${confirms} confirm run${confirms === 1 ? "" : "s"} (after the full suite on head and a check of the last green)`;
  // What a pass was without, and whether the culprit's red run was too (the last green's may have lacked more).
  const lacking = (r) => {
    const all = r ? usesNotPassed(r, step) : [];
    const inBoth = all.filter((d) => redWithout(culprit).includes(d));
    const here = all.filter((d) => !inBoth.includes(d));
    const parts = [
      ...(inBoth.length ? [`without ${names(inBoth)} (not passing there, nor where \`${step}\` was red)`] : []),
      ...(here.length ? [`without ${names(here)} (not passing there this time, but passing where \`${step}\` was red: the tests that want it were not run again there)`] : []),
    ];
    return parts.length ? ` ${parts.join(" and ")}` : "";
  };
  if (!unconfirmed && !stepRedIn(again, step)) {
    const seq = fileIncident(opts, board, summary, {
      severity: "p1",
      title: `\`${step}\` is flaky on main: red at \`${short(head)}\`, bisected to \`${short(culprit)}\` ${quoteSubject(info)}, which then passed when run again`,
      labels: { culprit, last_green: lastGreen, red_head: head, step, flaky: "true", ...alsoLabel },
      lines: [`Range \`${short(lastGreen)}..${short(head)}\` (${commits.length} first-parent commits, ${runsText}).${lacking(again) ? ` It passed${lacking(again)}.` : ""} Nothing reverted.`, ...alsoLines],
      tail: red?.tail || f.tail,
      logFile: red?.logFile || f.logFile,
    });
    return { result: { step, outcome: "flaky", incident: seq, culprit, culpritInfo: info, bisect }, incident: filed("flaky", seq, culprit) };
  }
  if (unsure) {
    const list = found.candidates.map(short);
    const several = list.length > 1;
    // Those before the culprit: run, but not in full, or never run (the bisect went past them on a later pass
    // without a step the culprit's red run had, so that pass does not clear them).
    const before = found.candidates.slice(0, -1);
    const partial = before.filter((sha) => runs.has(sha));
    const notRun = before.filter((sha) => !runs.has(sha));
    const uncleared = [
      ...(partial.length ? [`could not check it in full: ${ticked(partial)}`] : []),
      ...(notRun.length ? [`were not run, as a later commit passed, but without a step it uses that passed at \`${short(culprit)}\`, which clears none of them: ${ticked(notRun)}`] : []),
    ].join("; or ");
    const fix = [
      ...(unconfirmed ? [`fix \`${need}\` (flaky?)`] : partial.length ? ["fix the step it needs or uses on those commits"] : []),
      ...(notRun.length ? [`run \`${step}\` on those not run`] : []),
    ].join(", ");
    const seq = fileIncident(opts, board, summary, {
      severity: "p0",
      title: several
        ? `main went red on \`${step}\` at one of ${list.length} commits \`${list[0]}\`..\`${short(culprit)}\`: ${notRun.length ? `only the last was seen red, and those before it are not cleared (${partial.length} not checked in full, ${notRun.length} not run)` : "the step could not be checked in full on all but the last (a step it needs or uses failed there)"}`
        : `main went red on \`${step}\`, first seen red at \`${short(culprit)}\` ${quoteSubject(info)}, but not confirmed there (a step it ${needs} failed on ${confirms} confirm runs)`,
      labels: { culprit, last_green: lastGreen, red_head: head, step, candidates: list.join(",").slice(0, 250), ...alsoLabel, ...(unconfirmed ? { unconfirmed: "true" } : {}) },
      lines: [
        `Bisected \`${short(lastGreen)}..${short(head)}\`: ${commits.length} first-parent commits, ${runsText}. \`${short(culprit)}\` ${quoteSubject(info)} is the first commit it ran red on${unconfirmed ? `, once: on the confirm run${confirms === 1 ? "" : "s"} \`${need}\`, which \`${step}\` ${needs}, failed there, so \`${step}\` ${needs === "uses" ? "passed there without the tests that want it" : "never ran again"}` : ", twice"}${several ? `; the commits before it back to a green one ${uncleared}` : ""}.`,
        `Nothing reverted (the culprit is not known for sure). ${fix[0].toUpperCase()}${fix.slice(1)}, or find the culprit by hand.`,
        ...alsoLines,
      ],
      tail: red?.tail || f.tail,
      logFile: red?.logFile || f.logFile,
    });
    return { result: { step, outcome: "red", incident: seq, culprit, culpritInfo: info, bisect, revert: null }, incident: filed("candidates", seq, culprit) };
  }
  const parent = found.index > 0 ? commits[found.index - 1] : lastGreen;
  // The P0 goes out first; a revert (one more run of the failing step, or more if main moves) follows on it.
  const seq = fileIncident(opts, board, summary, {
    severity: "p0",
    title: `main went red at \`${short(culprit)}\` ${quoteSubject(info)}: \`${step}\``,
    labels: { culprit, last_green: lastGreen, red_head: head, step, ...(info.seq ? { merge_seq: String(info.seq) } : {}), ...alsoLabel },
    lines: [
      `Bisected \`${short(lastGreen)}..${short(head)}\`: ${commits.length} first-parent commits, ${runsText}; the culprit failed twice and its parent \`${short(parent)}\` passed${lacking(parent === lastGreen ? baseRun : runs.get(parent))}.`,
      ...alsoLines,
      ...(incidentOf.has(culprit) ? [`The same culprit broke another step this tick: #${incidentOf.get(culprit)}.`] : []),
      `Culprit: \`${culprit}\` ${quoteSubject(info)} by ${info.author}${info.seq ? ` (\`${MERGES_CHANNEL}\` #${info.seq}${info.branch ? `, branch \`${info.branch}\`` : ""}${info.item ? `, ${info.item}` : ""})` : ""}.`,
      opts.revert === "off" ? "Revert it (`git revert -m 1` for a merge) or fix forward; other lanes keep merging." : `Revert (\`--revert ${opts.revert}\`): being made and checked; the outcome follows here.`,
    ],
    tail: red?.tail || f.tail,
    logFile: red?.logFile || f.logFile,
  });
  let revert = null;
  if (opts.revert !== "off" && (seq || board.dry)) {
    revert = reverts.get(culprit);
    if (!revert) {
      revert = tryRevert(opts, deps, { culprit, head, info, step, lastGreen, check, log, sleep, summary });
      reverts.set(culprit, revert);
    }
    // One revert per culprit, checked on the step that found it first: say which step that was.
    const checkedOn = revert.step || step;
    const elsewhere = revert.step && revert.step !== step ? ` It was checked on \`${checkedOn}\`${incidentOf.has(culprit) ? ` (#${incidentOf.get(culprit)})` : ""}, the step this culprit broke first; \`${step}\` was not run on it: the next tick's full suite does.` : "";
    const said =
      revert.pushed === "main"
        ? `Reverted on main in \`${revert.commit}\` (\`${checkedOn}\` green on it, checked on the main it was pushed onto); the next tick runs the full suite.${elsewhere}`
        : revert.pushed === "queue"
          ? `Revert \`${short(revert.commit)}\` (\`${checkedOn}\` green on it) pushed to \`${revert.branch}\` and enqueued as p0 on \`${MERGES_CHANNEL}\`${revert.seq ? ` #${revert.seq}` : ""} (lane ${revert.lane}).${elsewhere}`
          : `No revert: ${revert.reason}.${elsewhere}`;
    if (seq) {
      writeOrNote(summary, board.reply(seq, `**green-main-watch:** ${said}`), `reply #${seq}`);
      if (revert.pushed) writeOrNote(summary, board.label(seq, { set: { revert: revert.commit } }), `label #${seq}`);
    }
  }
  // What is red on head may be another commit's (`headHad`), unless this step passed in full with the culprit reverted.
  const maybeMended = headHad.length > 0 && !(revert?.pushed && revert.step === step);
  // One reply a merge, and one more for a step it broke for sure after one that may be mended already.
  if (info.seq && seq && (!repliedRoots.has(info.seq) || (repliedRoots.get(info.seq) && !maybeMended))) {
    repliedRoots.set(info.seq, maybeMended);
    writeOrNote(
      summary,
      board.reply(info.seq, `**green-main-watch: this merge turned main red** (\`${step}\`, after the full post-merge suite). P0 incident: \`${opts.incidentChannel}\` #${seq}.${revert?.pushed === "main" ? ` Reverted in \`${short(revert.commit)}\`.` : revert?.pushed === "queue" ? ` Revert queued as #${revert.seq ?? "?"}.` : ""} ${maybeMended ? `But \`${step}\` was red on head with ${names(headHad)} passing, and here without: this may be mended already, and what is red on head another commit's (see the incident). If it is not mended, fix it` : "Fix it"}, then enqueue again.`),
      `reply #${info.seq}`,
    );
  }
  return { result: { step, outcome: "red", incident: seq, culprit, culpritInfo: info, bisect, revert }, incident: filed("regression", seq, culprit, revert?.pushed ? revert.commit : null, maybeMended ? { maybeMended } : {}) };
}

/** Whether a check of `step` failed on `step` itself, not on a step it needs (a verifier naming no step: itself). */
function stepRedIn(r, step) {
  if (r.ok) return false;
  if (!r.failed && !(Array.isArray(r.failures) && r.failures.length)) return true;
  return failuresOf(r).some((x) => x.step === step);
}

/** The steps `step` only uses that did not pass in the run `r`. */
function usesNotPassed(r, step) {
  const failed = new Set([...failuresOf(r).map((f) => f.step), ...(r.skipped || [])]);
  return ((r.steps || []).find((s) => s.name === step)?.uses || []).filter((d) => failed.has(d));
}

/**
 * Whether `step` passed in the run `r` as far as a red run of it could tell:
 * in full, or without steps it only uses that the red run was `without` too
 * (the same tests skipped in both).
 */
function passedLike(r, step, without) {
  return r.ok || failuresOf(r).every((f) => without.includes(f.step));
}

/** The step that failed in a check of a step that is not red itself (one it needs or uses). */
function needOf(r) {
  return failuresOf(r)[0]?.step || r.failed || "a needed step";
}

/** Whether that step is one `step` only uses: it ran and passed, without the tests that want the other. */
function onlyUsed(r, step) {
  return !!(r.steps || []).find((s) => s.name === step)?.uses?.includes(needOf(r));
}

function quoteSubject(info) {
  return `("${info.subject.replace(/`/g, "'").slice(0, 120)}")`;
}

function writeOrNote(summary, res, what) {
  summary.writes.push(what);
  if (res && res.ok === false) summary.notes.push(`${what} failed: ${res.error}`);
  return res;
}

function mustWrite(res, what) {
  if (res && res.ok === false) throw new Error(`${what} write refused: ${res.error}`);
}

/**
 * Posts the incident root on the incident channel; its seq, or null when the
 * post failed (then `summary.boardWriteFailed`, and the tick exits 1). A dry
 * run's post has no seq and is no failure.
 */
function fileIncident(opts, board, summary, { severity, title, labels, lines = [], tail: t, logFile }) {
  const body = [`**${severity.toUpperCase()} green-main-watch:** ${title}.`, "", ...lines];
  if (t) body.push("", "Failing output (tail):", "```", tail(t).slice(-6000), "```");
  if (logFile) body.push("", `Full log on the watcher: \`${logFile}\``);
  const all = { kind: "incident", severity, status: "open", source: STATE_KIND, ...labels };
  summary.incidentPosts = [...(summary.incidentPosts || []), { channel: opts.incidentChannel, labels: all, body: body.join("\n") }];
  summary.incidentPost = summary.incidentPosts[0];
  const res = board.post(opts.incidentChannel, body.join("\n"), all);
  summary.writes.push(`post ${opts.incidentChannel}`);
  if (!res.ok || (res.seq == null && !board.dry)) {
    summary.boardWriteFailed = true;
    summary.notes.push(`incident post failed: ${res.error || "no seq"}`);
    return null;
  }
  return res.seq ?? null;
}

/**
 * Makes a revert of the culprit on head, checks the failing step on it, and
 * pushes it the way `opts.revert` says. A revert pushed onto main is always
 * the very commit that was checked: when main moved, main-push is let go,
 * the revert made again on the new main and checked again, and main-push
 * taken again (at most 3 times). Neither push goes without the merge
 * train's AI attribution guard: a runner whose git identity is AI-attributed
 * makes no revert, and the revert commit is scanned right before each push
 * (a dry run says what it would hold); a hit, or a check that cannot run, is
 * a `reason`, nothing pushed. Returns { commit?, pushed?: "main"|"queue", reason? }.
 */
export function tryRevert(opts, deps, { culprit, head, info, step, lastGreen, check, log, sleep, summary }) {
  const { git, board } = deps;
  const why = `green-main-watch: \`${step}\` went red at this commit (last green ${short(lastGreen)}, red head ${short(head)}).`;
  const checked = (commit) => {
    try {
      const r = check({ tip: commit, onlyStep: step });
      if (r.ok) return null;
      if (!stepRedIn(r, step)) return `\`${r.failed}\`, which \`${step}\` ${onlyUsed(r, step) ? "uses" : "needs"}, ${failuresOf(r)[0].infra ? "was killed" : "is red"} with the revert (${short(commit)}): \`${step}\` could not be checked${onlyUsed(r, step) ? " in full" : ""}, not pushed`;
      return `\`${step}\` is still red with the revert (${short(commit)}): more than one commit is involved`;
    } catch (err) {
      if (err instanceof TickAbort) return `checking the revert ${short(commit)} was killed twice (${err.detail.step || step}): not pushed`;
      throw err;
    }
  };
  // The merge train's AI attribution guard (wip-common.sh's): a runner whose
  // own identity is AI-attributed makes no revert at all (nothing checked for
  // a commit that could never go up), and the very commit pushed, onto main or
  // the queue, is scanned last. A dry run says what a live run would hold. A
  // check that cannot run holds the revert too (fails closed) and is said on
  // the incident like any other refusal, never thrown out of the tick.
  const dry = opts.dryRun ? "dry run: " : "";
  const failed = (err) => `${dry}AI attribution check failed (${String(err?.message || err).trim()}): not pushed`;
  let runnerAi;
  try {
    runnerAi = runnerAiIdentity(git);
  } catch (err) {
    return { reason: failed(err) };
  }
  if (runnerAi.length) return { reason: `${dry}the runner's git identity is AI-attributed (${runnerAi.map((f) => f.text).join("; ")}): no revert made; ${AI_GUARD_STEP}` };
  const aiHeld = (onto, commit) => {
    let found;
    try {
      found = aiAttribution(git, `${onto}..${commit}`);
    } catch (err) {
      return failed(err);
    }
    return found.length ? `${dry}${aiSummary(found)} on the revert ${short(commit)} (${found.map((f) => f.text).join("; ")}): not pushed; ${AI_GUARD_STEP}` : null;
  };
  // The incident is filed by now: a git that fails is said on it too, never thrown out of the tick (the next would file it again).
  const revertOnto = (onto) => {
    try {
      return makeRevert(git, culprit, onto, { why });
    } catch (err) {
      return { ok: false, conflicts: [], reason: `the revert could not be made (${err.message}): not pushed` };
    }
  };
  const made = revertOnto(head);
  if (!made.ok) return { reason: `${made.reason}${made.conflicts?.length ? ` (${made.conflicts.join(", ")})` : ""}` };
  const out = (fields) => ({ step, ...fields });
  const red = checked(made.commit);
  if (red) return out({ commit: made.commit, reason: red });
  if (opts.dryRun) return out({ commit: made.commit, reason: aiHeld(head, made.commit) || "dry run: nothing pushed" });
  if (opts.revert === "queue") {
    const branch = `wip/green-main-revert-${culprit.slice(0, 10)}`;
    const held = aiHeld(head, made.commit);
    if (held) return out({ commit: made.commit, reason: held });
    const pushed = git.try(["push", "--quiet", opts.remote, `${made.commit}:refs/heads/${branch}`], { timeoutMs: opts.gitTimeoutMs });
    if (pushed.code !== 0) return out({ commit: made.commit, reason: `push to ${branch} failed: ${pushed.stderr.trim()}` });
    const lane = info.lane || laneOf(made.files);
    const res = board.post(
      MERGES_CHANNEL,
      `**green-main-watch: revert of \`${short(culprit)}\`** ${quoteSubject(info)}, which turned main red on \`${step}\`. Checked green on that step. Tier 0, p0.`,
      { status: "ready", lane, branch, commit: made.commit, tier: "0", priority: "p0", kind: "revert", reverts: culprit },
    );
    summary.writes.push(`post ${MERGES_CHANNEL}`);
    if (!res.ok) return out({ commit: made.commit, branch, reason: `pushed ${branch}, but enqueueing failed: ${res.error}` });
    return out({ commit: made.commit, pushed: "queue", branch, lane, seq: res.seq ?? null });
  }
  // --revert main: onto main itself, under main-push, never an unchecked commit.
  const mainPush = LOCKS["main-push"];
  const take = () => acquireLock(board, mainPush, opts.holder, { retries: opts.lockRetries ?? 0, waitMs: opts.lockWaitMs ?? 0, sleep });
  const letGo = (lock, at) => releaseMainPush(board, mainPush, opts.holder, at, lock.run, { sleep, summary });
  const ATTEMPTS = 3;
  let tip = made.commit;
  let onto = head;
  for (let attempt = 0; attempt < ATTEMPTS; attempt++) {
    // The last word before main moves, as the merge train's push gate: before main-push is taken, never held over it.
    const held = aiHeld(onto, tip);
    if (held) return out({ commit: tip, reason: held });
    const lock = take();
    if (!lock.ok) return out({ commit: tip, reason: `main-push (#${mainPush}) is held by ${lock.holder || "someone"}` });
    const pushed = git.try(["push", "--quiet", opts.remote, `${tip}:refs/heads/${opts.main}`], { timeoutMs: opts.gitTimeoutMs });
    if (pushed.code === 0) {
      letGo(lock, tip);
      log(`revert ${short(tip)} pushed onto ${opts.main}`);
      return out({ commit: tip, pushed: "main", onto, attempts: attempt + 1 });
    }
    git.try(["fetch", "--no-tags", "--quiet", opts.remote, `+refs/heads/${opts.main}:refs/remotes/${opts.remote}/${opts.main}`], { timeoutMs: opts.gitTimeoutMs });
    let moved;
    let ahead; // main went on from `onto`: the revert can be made again there
    try {
      moved = revParse(git, `refs/remotes/${opts.remote}/${opts.main}`);
      ahead = !!moved && moved !== onto && isAncestor(git, onto, moved);
    } catch (err) {
      return out({ commit: tip, reason: `push onto ${opts.main} refused, and where it is now could not be read (${err.message}): not pushed` });
    } finally {
      // Let main-push go before anything slow: the other lanes push while the revert is checked again.
      letGo(lock, null);
    }
    if (!ahead) return out({ commit: tip, reason: `push onto ${opts.main} refused: ${pushed.stderr.trim()}` });
    // The last attempt: a revert made and checked again now could never be pushed.
    if (attempt === ATTEMPTS - 1) break;
    const again = revertOnto(moved);
    if (!again.ok) return out({ commit: tip, reason: `main moved to ${short(moved)} and ${again.reason}${again.conflicts?.length ? ` (${again.conflicts.join(", ")})` : ""}` });
    log(`main moved to ${short(moved)}; revert made again as ${short(again.commit)} and checked again`);
    summary.notes.push(`main moved to ${short(moved)} under the revert; made again as ${short(again.commit)}`);
    const stillRed = checked(again.commit);
    if (stillRed) return out({ commit: again.commit, reason: `main moved to ${short(moved)} and ${stillRed}` });
    tip = again.commit;
    onto = moved;
  }
  return out({ commit: tip, reason: `main kept moving (${ATTEMPTS} pushes refused); revert not pushed` });
}

/**
 * Lets main-push (#15957) go, again on a refusal while it is still this run's
 * (a hub blip must not strand the train's lock until it goes stale). Not
 * ours any more (broken as stale by another): nothing to let go.
 */
export function releaseMainPush(board, seq, holder, head, run, { sleep = () => {}, summary = null, tries = 3 } = {}) {
  let last = null;
  for (let i = 0; i < tries; i++) {
    const res = releaseLock(board, seq, holder, head, run);
    if (!res || res.ok !== false) return { ok: true, tries: i + 1 };
    last = res.error;
    let labels = null;
    try {
      labels = board.readMessage(seq)?.labels || null;
    } catch {}
    if (labels && !(labels.lock === "claimed" && labels.holder === holder && (!run || labels.run === run))) return { ok: true, notOurs: true, tries: i + 1 };
    if (i < tries - 1) sleep(1000 * 2 ** i);
  }
  summary?.notes.push(`main-push (#${seq}) release refused ${tries} times (${last}): it stays claimed until it goes stale`);
  return { ok: false, error: last };
}
// ---------------------------------------------------------------------------
// CLI

function treeFs(dir) {
  return { exists: (p) => existsSync(join(dir, p)) };
}

export function humanSummary(s) {
  const lines = [`green-main-watch: ${s.status}${s.head ? ` (head ${short(s.head)}, last green ${short(s.last_green) || "none"})` : ""}`];
  if (s.step) lines.push(`  red step: ${s.step}`);
  if (s.culprit) lines.push(`  culprit: ${s.culprit}${s.culpritInfo ? ` ${quoteSubject(s.culpritInfo)}${s.culpritInfo.seq ? ` (#${s.culpritInfo.seq})` : ""}` : ""}`);
  if (s.bisect) lines.push(`  bisect: ${s.bisect.range} first-parent commits, ${s.bisect.tested.length} probes`);
  if (s.revert) lines.push(`  revert: ${s.revert.pushed ? `${s.revert.pushed} ${short(s.revert.commit)}${s.revert.seq ? ` (#${s.revert.seq})` : ""}` : s.revert.reason}`);
  if (s.incident) lines.push(`  incident: #${s.incident}`);
  if (s.abort) lines.push(`  stopped (${s.status}) at ${s.abort.step || "?"}: nobody blamed`);
  for (const h of s.hosted || []) if (h.red) lines.push(`  red on GitHub: ${h.workflow} ${h.run}${h.incident ? ` (#${h.incident})` : ""}`);
  if (s.lockHolder) lines.push(`  watcher lock held by ${s.lockHolder}`);
  for (const n of s.notes || []) lines.push(`  note ${n}`);
  return lines.join("\n");
}

const sleepSync = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

/**
 * A long-running watcher's logs: the newest `keep` verify logs (and none
 * older than `maxAgeMs`) stay in `dir`, the rest go. Only `verify-*.log`
 * files are touched. Returns the names removed.
 */
export function pruneLogs(dir, { keep = 200, maxAgeMs = 7 * 24 * 3600_000, now = Date.now(), rm = rmSync } = {}) {
  let names;
  try {
    names = readdirSync(dir);
  } catch {
    return [];
  }
  const logs = [];
  for (const name of names) {
    if (!/^verify-.*\.log$/.test(name)) continue;
    try {
      const st = statSync(join(dir, name));
      if (st.isFile()) logs.push({ name, at: st.mtimeMs });
    } catch {}
  }
  logs.sort((a, b) => b.at - a.at || (a.name < b.name ? 1 : -1));
  const removed = [];
  logs.forEach((l, i) => {
    if (i < keep && now - l.at <= maxAgeMs) return;
    rm(join(dir, l.name), { force: true });
    removed.push(l.name);
  });
  return removed;
}

/**
 * Loop mode's pruning between ticks: a log that cannot go (EPERM, EBUSY) is a
 * note in the watcher's log, never the end of the watcher. Returns the names
 * removed ([] on an error).
 */
export function pruneLoopLogs(dir, { keep, log = () => {}, ...rest } = {}) {
  try {
    const pruned = pruneLogs(dir, { keep, ...rest });
    if (pruned.length) log(`pruned ${pruned.length} old log file${pruned.length === 1 ? "" : "s"} in ${dir}`);
    return pruned;
  } catch (err) {
    log(`note: pruning old logs in ${dir} failed (${err.code || err.message}); the watcher keeps going`);
    return [];
  }
}

function main(argv) {
  let opts;
  try {
    opts = parseArgs(argv);
  } catch (err) {
    if (err instanceof UsageError) {
      process.stderr.write(`green-main-watch: ${err.message}\n${USAGE}\n`);
      return 2;
    }
    throw err;
  }
  if (opts.help) {
    process.stdout.write(`${USAGE}\n`);
    return 0;
  }
  if (opts.selfTest) {
    const test = join(dirname(fileURLToPath(import.meta.url)), "tests", "green-main-watch.test.mjs");
    return spawnSync(process.execPath, ["--test", test], { stdio: "inherit" }).status ?? 1;
  }
  if (opts.initState) {
    const res = new HubBoard().post(opts.incidentChannel, "**green-main-watch state.** Labels: `last_green` (main's newest commit green on the full suite), `lock` (taken by CAS for each tick), the open red incident. Written by pill/scripts/green-main-watch.mjs; never edit by hand while `lock=claimed`.", { kind: STATE_KIND, lock: "free" });
    if (!res.ok) {
      process.stderr.write(`green-main-watch: --init-state: ${res.error}\n`);
      return 1;
    }
    process.stdout.write(`${JSON.stringify({ state_seq: res.seq })}\n`);
    return 0;
  }
  const top = run("git", ["rev-parse", "--show-toplevel"], { cwd: opts.repo || process.cwd() });
  if (top.code !== 0) {
    process.stderr.write(`green-main-watch: ${opts.repo || process.cwd()} is not a git repository\n`);
    return 1;
  }
  const v = run("git", ["version"]).stdout.match(/(\d+)\.(\d+)/);
  if (v && (Number(v[1]) < 2 || (Number(v[1]) === 2 && Number(v[2]) < 40))) {
    process.stderr.write("green-main-watch: needs git 2.40 or newer (merge-tree --write-tree --merge-base)\n");
    return 1;
  }
  const git = makeGit(top.stdout.trim());
  opts.logDir = resolve(opts.logDir || join(tmpdir(), "green-main-watch", String(Date.now())));
  mkdirSync(opts.logDir, { recursive: true });
  opts.runId = newRunId();
  const log = (line) => process.stderr.write(`[green-main-watch${opts.dryRun ? " dry-run" : ""}] ${line}\n`);
  const hub = opts.stateSeq !== null || !opts.dryRun ? new HubBoard() : null;
  const board = opts.dryRun ? new DryBoard(hub) : hub;
  const breakStaleMs = opts.breakStaleLockMin * 60_000;
  let state;
  if (opts.dryRun) {
    let initial = {};
    try {
      if (opts.stateSeq !== null) initial = new BoardState(hub, opts.stateSeq, opts.holder).read();
      else if (opts.stateFile) initial = new FileState(opts.stateFile, opts.holder).read();
    } catch (err) {
      log(`state not read (${err.message}); starting empty`);
    }
    state = new MemoryState(initial);
  } else if (opts.stateSeq !== null) state = new BoardState(board, opts.stateSeq, opts.holder, { breakStaleMs, reclaimOwn: opts.reclaimOwn });
  else state = new FileState(opts.stateFile, opts.holder, { breakStaleMs, reclaimOwn: opts.reclaimOwn });
  const worktree = makeWorktree(git, opts.logDir);
  const verify = makeSuiteVerifier({ git, worktree, opts, log, fsOf: treeFs });
  const hostedRuns = opts.verifyCmd ? () => null : hostedRunsFor(opts, { git, log });
  let streak = 0;
  let last = null;
  try {
    for (;;) {
      let summary;
      try {
        summary = runTick(opts, { git, board, state, verify, hostedRuns: hostedRuns(), log, sleep: sleepSync });
      } catch (err) {
        log(`failed: ${err.message}`);
        if (opts.once || opts.dryRun) return 1;
        streak = last === err.message ? streak + 1 : 0;
        last = err.message;
        sleepSync(backoffMs(opts.interval * 1000, streak));
        continue;
      }
      if (opts.dryRun && board.writes) summary.dryRunWrites = board.writes.splice(0);
      process.stdout.write(`${opts.json ? JSON.stringify(summary) : humanSummary(summary)}\n`);
      if (!opts.once && !opts.dryRun) pruneLoopLogs(opts.logDir, { keep: opts.logKeep, log });
      // A refused incident post is a failure too: nothing on the board says main is red.
      const failed = summary.status === "infra-error" || summary.boardWriteFailed;
      if (opts.once || opts.dryRun) return failed ? 1 : summary.status === "lock-busy" ? 3 : 0;
      const bad = failed;
      streak = bad && last === summary.status ? streak + 1 : 0;
      last = bad ? summary.status : null;
      sleepSync(bad ? backoffMs(opts.interval * 1000, streak) : opts.interval * 1000);
    }
  } finally {
    worktree.dispose();
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
