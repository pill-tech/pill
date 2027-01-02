#!/usr/bin/env node
// pill-merge-train: the deterministic Step 6 merge runner (wiki
// `engineering/merge-train-and-throughput`). It drains one lane of the
// `waves/merges` queue into `origin/main` with no LLM turn on the happy path,
// and leaves a branch to people only when git or a check says so.
//
//   node pill/scripts/pill-merge-train.mjs --lane A|B|C|C-leaf [--max-batch N] [--once] [--dry-run]
//        [--repo DIR] [--remote origin] [--main main] [--holder thr_...]
//        [--verify] [--no-verify] [--verify-cmd 'sh ...'] [--reverify-on-move]
//        [--verify-mode local|boat-warm] [--sandbox-size xlarge] [--sandbox-ttl 28800] [--state-dir DIR] [--sandbox-root DIR]
//        [--push-mode auto|hub|git]
//        [--preflight-lookahead N | --no-preflight] [--adopt-leaf-from-c | --no-adopt-leaf-from-c]
//        [--transport auto|cli|mcp] [--board-snapshot FILE] [--interval 60] [--log-dir DIR] [--json]
//        [--rotate-over 120000] [--rotate-after-hours 12] [--auto-rotate | --no-auto-rotate]
//   node pill/scripts/pill-merge-train.mjs --self-test     (runs the offline suite)
//   node pill/scripts/pill-merge-train.mjs --roster-guard [--base REF] [--tip REF] [--fix] [--json]
//
// One batch, in order:
//   1. Read `waves/merges` roots labelled `status=ready, lane=<lane>`, sorted
//      by `priority` (or `prio`) p0 > p1 > p2 > unlabelled > p3, then by seq
//      (FIFO); take --max-batch (A 8, B 5, C 8, C-leaf 8). A root with a hold label
//      (`hold`, `release_hold`, `release_gate`, `merge_after`), or with
//      `stacks_on=<seq>` (or its alias `depends_on=<seq>`, which a live run
//      writes again as `stacks_on`) whose root is neither merged nor earlier
//      in the batch, waits. So does one whose `repo` label names another
//      repository than the checkout's remote (otherRepo): it is never looked
//      for here and takes no slot. A dry run also lists ready roots with no `lane` label.
//      Lanes C and C-leaf size the batch by what it touches (selectDynamicBatch):
//      up to 8 disjoint branches, at most 5 once two of them touch the hot
//      `pill/crates/hub/src/` or a `Cargo.lock`, so a bisect stays small.
//      Lane C-leaf (sub-lane of C) takes `lane=C-leaf` roots and, with
//      --adopt-leaf-from-c (its default), lane C roots whose own changes are
//      all leaf paths (isLeafCandidate: no core server/wire crate source, no
//      workspace manifest or lockfile, no toolchain): an adopted root is
//      relabelled `lane=C-leaf adopted_from=C` while it merges and goes back
//      to `lane=C` if it is put back or ejected.
//      Runner pre-flight (runnerAiIdentity): a live run whose own git
//      identity (`git var GIT_AUTHOR_IDENT`/`GIT_COMMITTER_IDENT`: user.name
//      and user.email, or GIT_AUTHOR_* and GIT_COMMITTER_*) is an AI author or
//      committer by wip-common.sh's patterns stops here as `ai-attribution`
//      (exit 1, backed off): it claims, locks and verifies nothing, since its
//      merge, squash and roster commits would only be refused at step 8. A
//      dry run notes it instead.
//   2. Take the lane's lock post in `ops/deploys` by compare-and-set
//      (`if lock=free`, `set lock=claimed holder=<thread>`): #15958 A,
//      #15959 B, #15961 C, #32115 C-leaf. Taken by someone else: exit 3,
//      nothing touched.
//      Lookahead pre-flight (--preflight-lookahead N, default 10 on C and
//      C-leaf): the next N ready roots beyond the batch are merged against
//      main with `git merge-tree` (no checkout, no check); one that already
//      conflicts with main (generated roster/icons files aside) is ejected
//      to `needs-rebase` by CAS from `ready` before it ever costs a batch.
//   3. Claim each candidate root (`if status=ready` -> `merging`,
//      `batch_holder`). A root someone else claimed first is skipped.
//   4. Find each branch: the reviewed `commit` label wins (the exact commit
//      Review 1 approved), then `origin/<branch>`, `origin/wip/<branch>`, then
//      a local `refs/heads/<branch>`. A root published on the hub alone
//      (`handoff=gho_...` or `pushed=no`: GitHub Ruleset 30433716 refuses
//      every branch but main) is fetched with the hub's `branch_fetch`, and
//      must be at exactly the reviewed `commit`; a hub that cannot be
//      reached puts it back to ready, never ejects it. Stack them on `origin/main` with git
//      plumbing only (`merge-tree --write-tree` + `commit-tree`, one
//      `Merge branch '<branch>' (#<seq>)` commit each, as main reads today, or
//      one single-parent commit for a root labelled `merge_strategy=squash`).
//      A branch whose changes are all on main already is marked merged
//      without a commit. A
//      branch that conflicts with main or with the batch is ejected at once
//      (`status=needs-rebase` + the conflicting files) and the batch goes on.
//      So is one carrying AI attribution (kind `ai-attribution`): an AI commit
//      trailer, or an AI author or committer, on any commit it would bring
//      (`<tip>..<sha>`), squashed or merged alike, as wip-push.sh refuses one
//      (wip-common.sh's patterns, CONTRIBUTING.md, `no_ai_attribution`).
//      And one that shares no commit with main (kind `unrelated-history`),
//      which git refuses to merge: its author replays it onto main.
//      A conflict only in the generated integration files (`roster.gen.ts`,
//      `icons.gen.ts`, either or both) is not one: they are written again
//      from the plugins.
//   5. If any branch touched `pill/plugins/integrations/**`, regenerate
//      `pill/client/app/src/settings/integrations/{roster,icons}.gen.ts` and
//      commit them onto the stack when they changed. A generator failure, or
//      a conflict marker left in either file, is a red check: bisected like
//      any other (and checked on main first, like any other).
//   6. Verify the stacked tree (--verify-mode local: in a worktree here;
//      boat-warm: in one kept, TTL-bounded boat.dev sandbox per lane, see
//      makeBoatWarmVerifier), scoped to the paths it changed (see
//      planVerification): tsc + vite build + touched/related node tests for
//      `pill/client/*`, pill/agent-skill's `npm test` when what its
//      committed pill-agent.mjs is built from changed (touchesAgentSkill),
//      the brand icon gate (check-brand-icons.mjs) when anything it reads
//      changed (touchesBrandIcons), the offline integrations audit and
//      roster check, the
//      scripts' own tests, pill/e2e/test/pill-deploy.test.mjs when a file in
//      PILL_DEPLOY_SURFACE changed (the train gates it before main moves; CI
//      runs it after), the prebuilt Office and PDF WASMs' SHA256SUMS + SOURCES
//      checks (each crate's client-wasm-sources.sh --check, no build, <1 s)
//      when a file one is built from changed (touchesOfficeWasm,
//      touchesPdfWasm; with the PDF one, its fonts' upstream pins,
//      pack-assets.py --check), the app's companion font built again
//      (ci/companion-font.sh) when it or what makes it changed
//      (touchesCompanionFont), the client's bundled licences against their
//      sources when either changed (touchesClientLicenses), and clippy + tests for only the Rust crates the
//      batch touched (untouched crates keep their Step 4 receipts).
//   7. Red: bisect the stack (smallest failing prefix), eject only the
//      culprit with the failing log, and verify what is left. Repeat until
//      green or empty.
//   8. Take `main-push` (#15957), fetch main again, re-stack onto it if it
//      moved (another lane landed), check that nothing in `<main>..<tip>`
//      carries AI attribution (the train's own commits and identity too: a
//      hit stops the batch as `ai-attribution`, every root not ejected back
//      to ready), push `<tip>:main` without force, and let `main-push` go.
//      --push-mode hub publishes the stack (`branch_publish`) and has the hub
//      push it with its own key (`branch_push`, a fast-forward alone; the
//      holder must be an uncapped Hive); git is a plain `git push`. auto (the
//      default) is hub over the thread's tool server, which alone has those
//      tools (a cloud sandbox holds no GitHub key), and git over `pill-hub`
//      or to a --remote other than origin, the only one the hub pushes to.
//      If main's move plans checks this batch also runs (always with
//      `--reverify-on-move`, never with `--no-reverify-on-move`; default
//      auto), main-push is let go, the batch verified again, and main-push
//      taken again (at most 3 times).
//   9. Label each merged root `status=merged, main_commit=<its merge commit>`,
//      reply, close its item, tell the wiki which paths changed, and free the
//      lane lock with `head=<sha>`.
//  10. With this run's own locks let go (a release that failed is logged and
//      kept in `summary.unreleasedLocks`; a sibling lane's runner on the same
//      thread, such as C beside C-leaf, may hold its own), look at the session
//      of the thread that runs the train (checkDrainerSession): at
//      --rotate-over tokens of context (default 120000) or
//      --rotate-after-hours (default 12; 0 turns either off) its session is
//      rotated in place with `thread.rotate`, so its next turn starts fresh,
//      told how this batch ended (no handoff where the hub's local key may
//      not leave one). Never `thread.send` or `thread.steer`: a
//      message could cap what the thread may push, a rotation changes nothing
//      but its session. Best effort, never a batch's failure; a dry run or
//      --no-auto-rotate only says it is due.
//
// Roster guard (--roster-guard; rosterGuard): step 5 alone, for a merge this
// train did not make. Every lane run regenerates the roster in step 5 and
// checks it in step 6; a batch stacked by hand (Lane C Batch 127b applied a
// patch in a sandbox and ran its own clippy + nextest) does neither, and
// shipped INT-10's five manifests with roster.gen.ts and icons.gen.ts behind
// them, red on CI's web job until a fix landed. So any merge made another way,
// on any lane, runs the guard on the commit it is about to push: it
// regenerates both files on --tip (default HEAD) as step 5 does and exits 1
// when they were behind (--fix fast-forwards HEAD, or the local branch --tip
// names, to the regenerated commit and exits 0). It checks every tip, not only
// one whose --base (default <remote>/<main>)..tip touched the integrations: a
// drift main already carries is healed by the next merge. It also runs the
// train's AI attribution scan over what main would gain (the merge's own
// commits and the guard's fixed one): a hit exits 1 and --fix moves nothing.
// And it lists the checks step 6 would run on that range (planVerification,
// any lane's Rust included), running none and changing no exit code: a hand
// merge picks its own, and one that left out pill/agent-skill's put a stale
// pill-agent.mjs on main (d07ceaed).
// No board, no lane, no holder; node, git and bash only.
//
// An ejected root's item is taken off its `merge-queue:` holds (CliBoard
// releaseMergeHold: `wait.remove` for that item alone; the hold stays for the
// roots still queued), so the author's rebase is ready work at once.
//
// Anything that throws before the push puts every root still `merging` by
// this holder back to `ready`; the locks are always given back.
//
// The board is reached through `pill-hub board ... --json`, `pill-hub cmd ...`
// and `pill-hub read ...` (`--transport cli`: `PILL_HUB_BIN`, default
// `pill-hub`, on the hub's own box; a thread speaks with `PILL_THREAD_TOKEN`),
// or as the same calls through the thread's own MCP tool server
// (`--transport mcp`: `PILL_TOOLS_AT` + `PILL_TOOLS_KEY`, as a thread on a
// remote node or in a cloud sandbox has them; the key never in a process's
// arguments). `--transport auto` (the default) takes mcp when those two are
// set and neither `PILL_HUB_BIN` nor `PILL_HUB_DATA` is. `--board-snapshot FILE` reads the queue and the lock
// posts from a saved `board_read` answer instead (dry runs only), for a box
// that cannot reach the hub's socket.
//
// Main is never assumed green: before a branch is blamed for a red check,
// main runs that same check on the same files. Red there, the batch stops
// (`base-red`): nobody blamed, nothing pushed, every root not ejected back to
// ready, back off. A check killed by a timeout or signal (exit >= 128) runs
// once more; killed again, the batch stops the same way (`infra-error`).
//
// Crash recovery: a live run needs a stable holder (--holder,
// PILL_MERGE_TRAIN_HOLDER or PILL_THREAD), and each run (each process) has its
// own id. Locks carry `holder`, `run`, `claimed_at`; claimed roots carry
// `batch_holder`, `batch_run`, `claimed_at`. Runs sharing a holder (lanes one
// thread started) never take each other's locks or touch each other's roots.
// --reclaim-own takes back a lock a dead run of this holder left (one with a
// `run` label: a lock taken by hand is never reclaimed); --break-stale-lock
// MIN takes one whose `claimed_at` is older than that. Either way, by CAS on
// the old holder and run, and that run's roots left `merging` go back to
// ready before the batch is selected.
//
// Queued code runs with buildVerifyEnv: toolchain variables only, never the
// runner's board token, git credentials or cloud and model keys.
//
// Exit: 0 done (merged, idle or all ejected), 1 failure (or base-red,
// infra-error, main-busy, ai-attribution), 2 usage, 3 lane lock busy.

import { spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { constants as osConstants, hostname, tmpdir } from "node:os";
import { basename, dirname, isAbsolute, join, normalize, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { drawingsIn } from "../../assets/brand/icon-system/tools/drawings.mjs";

export const LOCKS = Object.freeze({ "main-push": 15957, A: 15958, B: 15959, C: 15961, "C-leaf": 32115 });
export const LANES = Object.freeze(["A", "B", "C", "C-leaf"]);
/** Lanes C and C-leaf fill up to 8 disjoint branches; selectDynamicBatch caps a hot batch at HOT_MAX_BATCH. */
export const DEFAULT_MAX_BATCH = Object.freeze({ A: 8, B: 5, C: 8, "C-leaf": 8 });
export const HOT_MAX_BATCH = 5;
/** Lanes whose batch is sized by what it touches, and that look ahead for conflicts with main by default. */
export const DYNAMIC_LANES = Object.freeze(["C", "C-leaf"]);
export const DEFAULT_PREFLIGHT_LOOKAHEAD = 10;
/** boat-warm: the kept sandbox's bounds, and how much life it must have left to take a batch. */
export const SANDBOX_TTL_MIN = 600;
export const SANDBOX_TTL_MAX = 28_800;
export const SANDBOX_TTL_REFRESH_S = 1_800;
/** The fixed checkout path in a warm sandbox (sccache keys on it) and the sccache directory beside it. */
export const WARM_ROOT = "/workspace";
/** A warm sandbox's free disk, in GiB, under which a check first drops target/'s incremental folders, then all of target/. */
export const WARM_DISK_LOW_GIB = 25;
export const WARM_DISK_LEAST_GIB = 10;
/** A hold the merge queue put on an item: let go of when its root is ejected. */
export const MERGE_HOLD_PREFIX = "merge-queue:";
export const ROSTER_PATH = "pill/client/app/src/settings/integrations/roster.gen.ts";
export const ICONS_PATH = "pill/client/app/src/settings/integrations/icons.gen.ts";
export const BRANDS_PATH = "pill/client/app/src/views/brandIcons.gen.ts";
/** Every file ROSTER_GEN writes: a conflict only among these is resolved by running it again. */
export const GENERATED_PATHS = Object.freeze([ROSTER_PATH, ICONS_PATH, BRANDS_PATH]);
export const ROSTER_GEN = "pill/client/app/tools/gen-integrations-roster.mjs";
export const INTEGRATIONS_PREFIX = "pill/plugins/integrations/";
/** The marks of the brands no integration carries, which ROSTER_GEN reads too. */
export const BRAND_ICONS_PREFIX = "pill/client/app/brand-icons/";
/** The desktop shell's workspace, and the script that writes the git-ignored files its build.rs wants. */
export const DESKTOP_WORKSPACE = "pill/desktop/Cargo.toml";
export const DESKTOP_PLACEHOLDERS = "pill/desktop/scripts/placeholders.sh";
/** The pill-link stack scan's workspace: its Cargo.lock is git-ignored, cut down from pill/Cargo.lock on each use (its run.sh). */
const STACK_SCAN_WORKSPACE = "pill/scripts/pill-link-stack-scan/Cargo.toml";
/** The tear model tests: a workspace of its own over pill/'s crates by path, so no `-p` run in pill/ compiles it. */
export const TEAR_HOSTS_WORKSPACE = "pill/tear-hosts/Cargo.toml";
/** pill-node's workspace (the thread engine's SQLite is not the record's): over pill/'s crates and the root workspace's zeron-* ones by path. */
export const NODE_WORKSPACE = "pill/crates/node/Cargo.toml";
/**
 * The workspaces that build on another's crates by path, so no `-p` run in
 * that one compiles them: planVerification checks each when such a crate
 * changes. `inherits`: the workspace manifests those crates take their
 * versions and dependencies from.
 *
 * Seconds of `cargo check --locked --workspace --all-targets` on boat.dev
 * (large, no sccache), cold / after a pill-proto change (pill-release, for
 * the desktop shell):
 *   tear-hosts  157 / 66
 *   pill-node   191 / 103
 *   desktop      60 / 3     boat.dev's image has the GTK and WebKitGTK headers tauri wants;
 *                          another Linux runner needs them (pill/desktop/scripts/check.sh)
 * Left out, as they link no crate from outside their own folder: pdf-wasm,
 * and pill-node's vm/krun and vm/krun/krunfw.
 */
export const SEPARATE_WORKSPACES = Object.freeze([
  { manifest: TEAR_HOSTS_WORKSPACE, inherits: ["pill/Cargo.toml"] },
  { manifest: NODE_WORKSPACE, inherits: ["pill/Cargo.toml", "Cargo.toml"] },
  { manifest: DESKTOP_WORKSPACE, inherits: ["pill/Cargo.toml"] },
]);
/** pill-deploy's suite, and every file it runs or reads: a change to one runs it. */
export const PILL_DEPLOY_TEST = "pill/e2e/test/pill-deploy.test.mjs";
export const PILL_DEPLOY_SURFACE = Object.freeze([
  PILL_DEPLOY_TEST,
  "pill/scripts/pill-deploy",
  "pill/scripts/macos-sign.sh",
  "pill/scripts/boat-rust-env.sh",
  "pill/crates/node/pill-node.entitlements",
  "pill/e2e/lib/install.mjs",
]);
/**
 * check-macos-entitlements.sh's offline test, and what runs it beside that script: each entitlements plist it holds to a
 * number of keys, and check-macos-signatures.sh, which reads them back from a release.
 */
export const ENTITLEMENTS_TEST = "pill/scripts/tests/check-macos-entitlements.sh";
export const ENTITLEMENTS_SURFACE = Object.freeze([
  "pill/scripts/check-macos-signatures.sh",
  "pill/crates/node/vm/krun/pill-vm-krun.entitlements",
  "pill/crates/node/vm/darwin/pill-vm-darwin.entitlements",
  "pill/packaging/cua-driver.entitlements",
  "pill/crates/node/pill-node.entitlements",
  "pill/crates/dictation-worker/pill-dictation-worker.entitlements",
  "pill/desktop/Pill.entitlements",
  "pill/mobile/ios/App/App/App.entitlements",
]);
/**
 * The macOS signing scripts' offline test, and what it checks that is no script of its own name: pill-dictation-worker's
 * entitlements (that one key, given to no other program), macos-sign.sh, which refuses them to any other and signs with
 * the rest, and check-macos-signatures.sh, whose entitlements_wrong must be sign-macos-tarballs.sh's own. Not the
 * desktop and iOS apps' entitlements, which it does not read.
 */
export const SIGN_MACOS_TEST = "pill/scripts/tests/sign-macos-tarballs.sh";
export const SIGN_MACOS_SURFACE = Object.freeze([
  "pill/scripts/macos-sign.sh",
  ...ENTITLEMENTS_SURFACE.filter((file) => !/^pill\/(?:desktop|mobile)\//.test(file)),
]);
/**
 * The prebuilt Office WASM's light check (SHA256SUMS + the SOURCES fingerprint,
 * no build) and its own test. Run from pill/.
 */
export const OFFICE_WASM_SOURCES = "pill/crates/office-wasm/scripts/client-wasm-sources.sh";
export const OFFICE_WASM_SOURCES_TEST = "pill/scripts/tests/client-wasm-sources.sh";
/** The prebuilt Office WASM's folder in the app. */
export const OFFICE_WASM_PREBUILT = "pill/client/app/src/deliverables/office/wasm/";
/** The prebuilt PDF WASM's light check, as Office's, and its own test. */
export const PDF_WASM_SOURCES = "pill/crates/pdf-wasm/scripts/client-wasm-sources.sh";
export const PDF_WASM_SOURCES_TEST = "pill/scripts/tests/pdf-wasm-sources.sh";
/** The prebuilt PDF WASM's folder in the app. */
export const PDF_WASM_PREBUILT = "pill/client/app/src/deliverables/pdf/wasm/";
/** Holds the PDF engine's fonts and their licences to their publishers' sha256s (`--check`: offline, no build). */
export const PDF_FONT_PINS = "pill/crates/pdf-wasm/scripts/pack-assets.py";
/** Builds the app's companion to Instrument Sans again and holds the shipped one to it, byte for byte (Linux; fetches uv, its tools and Inter). */
export const COMPANION_FONT = "pill/scripts/ci/companion-font.sh";
/** Holds the licence texts and notices the client ships to their sources (`--check`: offline, no build). */
export const CLIENT_LICENSES = "pill/scripts/client-licenses.mjs";
/** The brand icon gate every release runs, and the list of drawings that may stay outside the sprite, file by file. */
export const BRAND_ICONS = "pill/scripts/check-brand-icons.mjs";
export const BRAND_ICONS_OUTSIDE = "assets/brand/icon-system/inventory/outside-sprite.json";
/** What finds a drawing in code (drawingsIn): this train and its tests import it. */
export const BRAND_DRAWINGS = "assets/brand/icon-system/tools/drawings.mjs";
/**
 * Every file outside pill/scripts that the scripts' node tests load, themselves or through the scripts they import, or
 * run as a program (green-main-watch.test.mjs runs run-tests.mjs, which loads test-shard.mjs): a change to one runs those
 * tests too (planVerification). Their own test follows the imports, from the programs it names too, and holds this list
 * to them.
 */
export const SCRIPT_TESTS_IMPORT = Object.freeze([
  BRAND_DRAWINGS,
  "pill/client/app/tools/list-unit-tests.mjs",
  "pill/client/app/tools/run-directly.mjs",
  "pill/client/app/tools/run-tests.mjs",
  "pill/client/app/tools/test-shard.mjs",
  "pill/mobile/scripts/kotlin-source.mjs",
  "pill/mobile/scripts/swift-source.mjs",
]);
/**
 * The test that holds HANDOFF_GONE and PUSH_NOT_ALLOWED to the words the hub refuses with, the name pattern that runs
 * it alone, and the sources it reads them in: a change to one runs it (planVerification), so a reworded refusal is
 * stopped before main has it, not taken for one that may pass. The test holds this list to what it reads.
 */
export const HUB_WORDS_GUARD = Object.freeze({
  test: "pill/scripts/tests/pill-merge-train.test.mjs",
  pattern: "which refusals are for good",
  files: Object.freeze(["pill/crates/git-handoff/src/lib.rs", "pill/crates/hub/src/git_handoff.rs", "pill/crates/proto/src/wire.rs"]),
});
/** Where the hub and the app name what they keep in Windows' credentials: the desktop installer's test holds its hooks to those names. */
export const WINDOWS_KEY_NAMES = Object.freeze(["pill/crates/hub/src/keys/os_store.rs", "pill/desktop/src/device_token.rs"]);
/**
 * The Windows desktop installer's test (offline, with stand-ins for Tauri), and what it reads that is no script of its
 * own name: the installer's hooks and configurations, the names the hooks repeat, the offer of source, and the scripts
 * the build runs.
 */
export const WINDOWS_DESKTOP_TEST = "pill/scripts/tests/build-windows-desktop.sh";
export const WINDOWS_DESKTOP_SURFACE = Object.freeze([
  "pill/desktop/windows/",
  "pill/desktop/tauri.windows.conf.json",
  "pill/desktop/chinese/tauri.windows.json",
  "pill/packaging/WRITTEN_OFFER.txt",
  "pill/scripts/check-windows-crt.py",
  "pill/scripts/windows-files-list.py",
  "pill/scripts/check-nsis-removes.py",
  "pill/scripts/tests/fake-pe.py",
  ...WINDOWS_KEY_NAMES,
]);
/**
 * The Windows signing script's test (offline, with a stand-in signer and Tauri), and what it runs or reads that is no
 * script of its own name: the scripts a signing runs, the installer's hooks and configurations, the offer of source,
 * the two files that each pin the Tauri CLI, which it holds to one version (build-release.sh, release.yml), the
 * script whose plugins the signing's are held to (build-windows-desktop.sh), and the desktop app's Cargo.toml, which
 * names the crates a signing copies. Left out: the other Cargo.toml files the test copies (pill's, crates/release's
 * and crates/platform's), as nothing in it reads what they say, and WINDOWS_KEY_NAMES, which it never opens.
 */
export const SIGN_WINDOWS_TEST = "pill/scripts/tests/sign-windows-release.sh";
export const SIGN_WINDOWS_SURFACE = Object.freeze([
  ...WINDOWS_DESKTOP_SURFACE.filter((f) => !WINDOWS_KEY_NAMES.includes(f)),
  "pill/scripts/sign-windows-file.py",
  "pill/scripts/sign-windows-file.ps1",
  "pill/scripts/package.sh",
  "pill/scripts/build-release.sh",
  "pill/scripts/build-windows-desktop.sh",
  "pill/desktop/Cargo.toml",
  ".github/workflows/release.yml",
]);
/** The test of CI's sharded offline tests, and what it reads that is no script of its own name: the splitter and ci.yml's jobs around it. */
export const OFFLINE_SHARDS_TEST = "pill/scripts/tests/offline-tests.sh";
export const OFFLINE_SHARDS_SURFACE = Object.freeze(["pill/scripts/ci/offline-tests.sh", ".github/workflows/ci.yml"]);
const PRIORITY_RANK = { p0: 0, p1: 1, p2: 2 }; // unlabelled ranks 3, p3 and lower after it
/** Labels a coordinator puts on a root to keep it out of a batch for now. */
export const HOLD_LABELS = Object.freeze(["hold", "release_hold", "release_gate", "merge_after"]);
/**
 * The step name a failed regeneration of roster.gen.ts and icons.gen.ts (the
 * generator exits non-zero, or a conflict marker is left in either file) is
 * reported (and bisected) under.
 */
export const ROSTER_STEP = "integrations: roster regeneration";
export const LOCKHASH_FILE = ".merge-train-lockhash";
/** The largest changed-files list passed inline as PILL_MERGE_TRAIN_FILES (always in PILL_MERGE_TRAIN_FILES_FILE). */
export const INLINE_FILES_MAX = 32 * 1024;
const LOG_TAIL_LINES = 60;
/** --rotate-over and --rotate-after-hours: when the session of the thread running the train is due a rotation. */
export const DEFAULT_ROTATE_OVER = 120_000;
export const DEFAULT_ROTATE_AFTER_HOURS = 12;
const USAGE = `usage: node pill/scripts/pill-merge-train.mjs --lane A|B|C|C-leaf [--max-batch N] [--once] [--dry-run]
       [--repo DIR] [--remote origin] [--main main] [--holder ID] [--verify] [--no-verify]
       [--verify-cmd CMD] [--reverify-on-move | --no-reverify-on-move] [--reclaim-own] [--break-stale-lock MIN]
       [--verify-mode local|boat-warm] [--sandbox-size SIZE] [--sandbox-ttl SECS] [--state-dir DIR] [--sandbox-root DIR]
       [--push-mode auto|hub|git]
       [--preflight-lookahead N | --no-preflight] [--adopt-leaf-from-c | --no-adopt-leaf-from-c]
       [--git-timeout SECS] [--transport auto|cli|mcp] [--board-snapshot FILE] [--interval SECS] [--log-dir DIR] [--json]
       [--rotate-over TOKENS] [--rotate-after-hours HOURS] [--auto-rotate | --no-auto-rotate]
A live run needs a stable holder: --holder, PILL_MERGE_TRAIN_HOLDER or PILL_THREAD.
       node pill/scripts/pill-merge-train.mjs --roster-guard [--base REF] [--tip REF] [--fix] [--repo DIR] [--json]
Any merge not made by a lane run (a batch stacked by hand) runs the roster guard before main-push, and the checks it lists.`;

/** A batch stopped without blaming any branch: `base-red`, `infra-error`, `main-busy` or `ai-attribution`. */
export class BatchAbort extends Error {
  constructor(status, detail = {}) {
    super(`${status}${detail.step ? ` at ${detail.step}` : ""}`);
    this.status = status;
    this.detail = detail;
  }
}

// ---------------------------------------------------------------------------
// Arguments

export function parseArgs(argv) {
  const opts = {
    lane: null,
    maxBatch: null,
    maxBatchExplicit: false,
    verifyMode: "local", // "local" | "boat-warm"
    sandboxSize: "xlarge",
    sandboxTtl: SANDBOX_TTL_MAX,
    stateDir: null,
    sandboxRoot: null, // null: WARM_ROOT (/workspace), else $HOME/merge-train-warm in the sandbox
    preflightLookahead: null, // null: DEFAULT_PREFLIGHT_LOOKAHEAD on lanes C and C-leaf, else 0
    adoptLeafFromC: null, // null: on for C-leaf
    dryRun: false,
    once: false,
    repo: null,
    remote: "origin",
    main: "main",
    holder: process.env.PILL_MERGE_TRAIN_HOLDER || process.env.PILL_THREAD || null,
    verify: null, // null: on for a real run, off for a dry run
    verifyCmd: process.env.PILL_MERGE_TRAIN_VERIFY_CMD || null,
    reverifyOnMove: "auto", // "auto" | "always" | false
    breakStaleLockMin: null,
    reclaimOwn: false,
    gitTimeoutMs: 120_000,
    boardSnapshot: null,
    transport: "auto", // "auto" | "cli" | "mcp": see pickTransport
    pushMode: "auto", // "auto" | "hub" | "git": see pushesThroughHub
    interval: 60,
    logDir: null,
    json: false,
    warmNodeModules: true,
    pushRetries: 3,
    lockRetries: 20,
    lockWaitMs: 15_000,
    selfTest: false,
    help: false,
    rosterGuard: false,
    guardBase: null, // null: <remote>/<main>
    guardTip: null, // null: HEAD
    guardFix: false,
    rotateOver: null, // null: PILL_MERGE_TRAIN_ROTATE_OVER, else DEFAULT_ROTATE_OVER; 0: no token mark
    rotateAfterHours: null, // null: PILL_MERGE_TRAIN_ROTATE_AFTER_HOURS, else DEFAULT_ROTATE_AFTER_HOURS; 0: no age mark
    autoRotate: null, // null: on unless PILL_MERGE_TRAIN_AUTO_ROTATE=0; never in a dry run
  };
  const valued = {
    "--lane": (v) => (opts.lane = normalizeLane(v)),
    "--max-batch": (v) => {
      opts.maxBatch = int(v, "--max-batch");
      opts.maxBatchExplicit = true;
    },
    "--verify-mode": (v) => (opts.verifyMode = String(v).toLowerCase()),
    "--sandbox-size": (v) => (opts.sandboxSize = v),
    "--sandbox-ttl": (v) => (opts.sandboxTtl = int(v, "--sandbox-ttl")),
    "--state-dir": (v) => (opts.stateDir = v),
    "--sandbox-root": (v) => (opts.sandboxRoot = v),
    "--preflight-lookahead": (v) => (opts.preflightLookahead = int(v, "--preflight-lookahead")),
    "--repo": (v) => (opts.repo = v),
    "--remote": (v) => (opts.remote = v),
    "--main": (v) => (opts.main = v),
    "--holder": (v) => (opts.holder = v),
    "--verify-cmd": (v) => (opts.verifyCmd = v),
    "--board-snapshot": (v) => (opts.boardSnapshot = v),
    "--transport": (v) => (opts.transport = String(v).toLowerCase()),
    "--push-mode": (v) => (opts.pushMode = String(v).toLowerCase()),
    "--interval": (v) => (opts.interval = int(v, "--interval")),
    "--log-dir": (v) => (opts.logDir = v),
    "--push-retries": (v) => (opts.pushRetries = int(v, "--push-retries")),
    "--lock-retries": (v) => (opts.lockRetries = int(v, "--lock-retries")),
    "--break-stale-lock": (v) => (opts.breakStaleLockMin = int(v, "--break-stale-lock")),
    "--git-timeout": (v) => (opts.gitTimeoutMs = int(v, "--git-timeout") * 1000),
    "--rotate-over": (v) => (opts.rotateOver = nonNegative(v, "--rotate-over")),
    "--rotate-after-hours": (v) => (opts.rotateAfterHours = nonNegative(v, "--rotate-after-hours")),
    "--base": (v) => (opts.guardBase = v),
    "--tip": (v) => (opts.guardTip = v),
  };
  const switches = {
    "--dry-run": () => (opts.dryRun = true),
    "--once": () => (opts.once = true),
    "--verify": () => (opts.verify = true),
    "--no-verify": () => (opts.verify = false),
    "--reverify-on-move": () => (opts.reverifyOnMove = "always"),
    "--no-reverify-on-move": () => (opts.reverifyOnMove = false),
    "--reclaim-own": () => (opts.reclaimOwn = true),
    "--no-preflight": () => (opts.preflightLookahead = 0),
    "--adopt-leaf-from-c": () => (opts.adoptLeafFromC = true),
    "--no-adopt-leaf-from-c": () => (opts.adoptLeafFromC = false),
    "--auto-rotate": () => (opts.autoRotate = true),
    "--no-auto-rotate": () => (opts.autoRotate = false),
    "--json": () => (opts.json = true),
    "--no-warm-node-modules": () => (opts.warmNodeModules = false),
    "--self-test": () => (opts.selfTest = true),
    "--roster-guard": () => (opts.rosterGuard = true),
    "--fix": () => (opts.guardFix = true),
    "--help": () => (opts.help = true),
    "-h": () => (opts.help = true),
  };
  const seen = new Set();
  for (let i = 0; i < argv.length; i++) {
    let word = argv[i];
    let inline = null;
    const eq = word.indexOf("=");
    if (word.startsWith("--") && eq > 0) {
      inline = word.slice(eq + 1);
      word = word.slice(0, eq);
    }
    seen.add(word);
    if (valued[word]) {
      const value = inline ?? argv[++i];
      if (value === undefined) throw new UsageError(`${word} needs a value`);
      valued[word](value);
    } else if (switches[word] && inline === null) {
      switches[word]();
    } else {
      throw new UsageError(`unknown argument: ${argv[i]}`);
    }
  }
  // The roster guard needs no lane, board or holder: any merge, on any lane, runs it before main-push.
  // A lane flag beside it is refused, not ignored: `--roster-guard --dry-run --fix` must not move HEAD.
  if (opts.rosterGuard) {
    if (opts.lane) throw new UsageError("--roster-guard takes no --lane: it runs the same on every lane");
    const foreign = [...seen].filter((w) => !ROSTER_GUARD_FLAGS.includes(w));
    if (foreign.length) throw new UsageError(`--roster-guard takes only ${ROSTER_GUARD_FLAGS.join(", ")}; not ${foreign.join(", ")}`);
    return opts;
  }
  if (opts.help || opts.selfTest) return opts;
  if (opts.guardBase || opts.guardTip || opts.guardFix) throw new UsageError("--base, --tip and --fix are --roster-guard's");
  if (!LANES.includes(opts.lane)) throw new UsageError("--lane must be A, B, C or C-leaf");
  if (opts.maxBatch === null) opts.maxBatch = DEFAULT_MAX_BATCH[opts.lane];
  if (opts.maxBatch < 1) throw new UsageError("--max-batch must be at least 1");
  if (!["local", "boat-warm"].includes(opts.verifyMode)) throw new UsageError("--verify-mode must be local or boat-warm");
  if (!TRANSPORTS.includes(opts.transport)) throw new UsageError("--transport must be auto, cli or mcp");
  if (!PUSH_MODES.includes(opts.pushMode)) throw new UsageError("--push-mode must be auto, hub or git");
  if (opts.pushMode === "hub" && opts.remote !== "origin") throw new UsageError(HUB_PUSHES_ORIGIN);
  opts.sandboxTtl = clampTtl(opts.sandboxTtl);
  if (opts.preflightLookahead === null) opts.preflightLookahead = DYNAMIC_LANES.includes(opts.lane) ? DEFAULT_PREFLIGHT_LOOKAHEAD : 0;
  if (opts.preflightLookahead < 0) throw new UsageError("--preflight-lookahead is 0 or more");
  if (opts.adoptLeafFromC === null) opts.adoptLeafFromC = opts.lane === "C-leaf";
  if (opts.adoptLeafFromC && opts.lane !== "C-leaf") throw new UsageError("--adopt-leaf-from-c is lane C-leaf's");
  if (!opts.stateDir) opts.stateDir = join(process.env.HOME || tmpdir(), ".pill", "merge-train-state");
  if (opts.verify === null) opts.verify = !opts.dryRun;
  if (opts.boardSnapshot && !opts.dryRun) throw new UsageError("--board-snapshot is read-only: use it with --dry-run");
  if (opts.breakStaleLockMin !== null && opts.breakStaleLockMin < 1) throw new UsageError("--break-stale-lock is at least 1 minute");
  opts.rotateOver ??= envNonNegative("PILL_MERGE_TRAIN_ROTATE_OVER", DEFAULT_ROTATE_OVER);
  opts.rotateAfterHours ??= envNonNegative("PILL_MERGE_TRAIN_ROTATE_AFTER_HOURS", DEFAULT_ROTATE_AFTER_HOURS);
  opts.autoRotate = !opts.dryRun && (opts.autoRotate ?? process.env.PILL_MERGE_TRAIN_AUTO_ROTATE !== "0");
  if (!opts.holder) {
    // A live run's claims must be recognisable by its next run (crash recovery), so the holder is never made up.
    if (!opts.dryRun) throw new UsageError("a live run needs a stable holder: --holder, PILL_MERGE_TRAIN_HOLDER or PILL_THREAD");
    opts.holder = `pill-merge-train@${hostname()}`;
  }
  return opts;
}

export class UsageError extends Error {}

/** Every flag `--roster-guard` takes; anything else beside it is a UsageError. */
export const ROSTER_GUARD_FLAGS = Object.freeze(["--roster-guard", "--base", "--tip", "--fix", "--json", "--repo", "--remote", "--main", "--help", "-h"]);

/** A lane as LOCKS names it: `a` -> `A`, `c-leaf` / `C-LEAF` -> `C-leaf`; anything else upper-cased (and refused later). */
export function normalizeLane(value) {
  const v = String(value ?? "").trim();
  if (/^c-leaf$/i.test(v)) return "C-leaf";
  return v.toUpperCase();
}

/** --sandbox-ttl held to what a provider keeps a sandbox for: 600..28800 seconds. */
export function clampTtl(seconds) {
  const n = Number(seconds);
  if (!Number.isFinite(n)) return SANDBOX_TTL_MAX;
  return Math.min(SANDBOX_TTL_MAX, Math.max(SANDBOX_TTL_MIN, Math.round(n)));
}

function int(value, name) {
  const n = Number.parseInt(value, 10);
  if (!Number.isFinite(n) || String(n) !== String(value).trim()) throw new UsageError(`${name} is a whole number`);
  return n;
}

function nonNegative(value, name) {
  const word = String(value).trim();
  if (!/^\d+(\.\d+)?$/.test(word)) throw new UsageError(`${name} is a number, 0 or more`);
  return Number(word);
}

/** A non-negative number from the environment; unset or blank is `fallback`. */
function envNonNegative(name, fallback) {
  const value = process.env[name];
  return value === undefined || value.trim() === "" ? fallback : nonNegative(value, name);
}

// ---------------------------------------------------------------------------
// Queue

/** Roots of `waves/merges` ready for this lane, best first. */
export function sortCandidates(posts, lane) {
  const seen = new Set();
  const out = [];
  for (const post of posts) {
    if (!post || typeof post.seq !== "number" || seen.has(post.seq)) continue;
    const labels = post.labels || {};
    if (labels.status !== "ready") continue;
    if (normalizeLane(labels.lane) !== lane) continue;
    if (!labels.branch && !labels.commit) continue;
    seen.add(post.seq);
    out.push(post);
  }
  return out.sort((a, b) => priorityRank(a.labels) - priorityRank(b.labels) || a.seq - b.seq);
}

/** `owner/name`, lowercased, or null for anything else. */
function repoName(value) {
  const name = String(value ?? "").trim().toLowerCase();
  return /^[\w.-]+(\/[\w.-]+)+$/.test(name) ? name : null;
}

/** `s` without the slashes at its end, in linear time: `/\/+$/` retries a long run of them from each one. */
function trimSlashes(s) {
  let end = s.length;
  while (s[end - 1] === "/") end--;
  return s.slice(0, end);
}

/** The repository a remote's URL names (`https://host/owner/name.git`, `git@host:owner/name`), as repoName; null for a path. */
export function repoOfUrl(url) {
  const m = /^(?:(?:https?|ssh|git):\/\/[^/]+\/|[^/:]+:(?!\/))(.+?)(?:\.git)?$/i.exec(trimSlashes(String(url ?? "").trim()));
  return m ? repoName(m[1]) : null;
}

/** A `repo` label's own words: lowercased, with no `/` or `.git` at its end. */
function labelWords(value) {
  return trimSlashes(String(value ?? "").trim().toLowerCase()).replace(/\.git$/, "");
}

/** A GitHub address, with or without its scheme, and the `owner` and `name` it starts with. */
const GITHUB_ADDRESS = /^(?:[a-z]+:\/\/)?(?:[^/@]*@)?(?:www\.)?github\.com(?::\d+\/|[:/])([\w.-]+\/[\w.-]+)(?=[/?#]|$)/;

/**
 * The same link without its host (`owner/name/pull/1`), known by GitHub's own word third and something after it: any
 * other path this deep may be a whole name (`group/sub/name`). No dot in the owner, as GitHub has none: that is a host.
 */
const GITHUB_PATH = /^([\w-]+\/[\w.-]+)\/(?:pull|issues|discussions|tree|blob|blame|raw|commits?|compare|releases|actions|wiki)\/[^/]/;

/** What a `repo` label says for "no repository". Not `main` or the like: a bare word may be a repository's name. */
const NO_REPO = new Set(["none", "n/a", "null", "undefined", "-"]);

/**
 * The repository a root's `repo` label names, however it is spelled: a remote's URL, `github.com/owner/name`, a `.git`
 * at its end, a link to something in a GitHub repository (`https://github.com/owner/name/pull/1`), all as `owner/name`;
 * a bare `name` as it is. `own` (the checkout's, repoOfUrl) as written is `own`: `group.x/sub/name` may be a whole
 * name, not a host's `sub/name`. Null for anything else, and for a word that says there is none (NO_REPO).
 */
function labelRepo(value, own = null) {
  const name = labelWords(value);
  if (own && name === own) return own;
  if (NO_REPO.has(name)) return null;
  const github = GITHUB_ADDRESS.exec(name) ?? GITHUB_PATH.exec(name);
  if (github) return github[1].replace(/\.git$/, "");
  const url = repoOfUrl(value);
  if (url) return url;
  const path = name.replace(/^[a-z\d-]+(?:\.[a-z\d-]+)+\/(?=[^/]+\/)/, "");
  return repoName(path) ?? (/^[\w.-]+$/.test(path) ? path : null);
}

/**
 * The repository `labels.repo` names (labelRepo) when it is not `repo` (the
 * checkout's, repoOfUrl), or null: one of them names none, or they agree. A
 * bare name is held against the checkout's own name alone. Such a root is
 * left ready, not ejected: a train run in its own repository takes it, and a
 * train run in the wrong checkout ejects nobody.
 */
export function otherRepo(labels, repo) {
  const named = labelRepo(labels?.repo, repo);
  if (!repo || !named) return null;
  return named === (named.includes("/") ? repo : repo.split("/").at(-1)) ? null : named;
}

/** `priority` (or the older `prio`) p0..p2 first, unlabelled next, p3 and below last. */
export function priorityRank(labels) {
  const p = String(labels.priority || labels.prio || "").toLowerCase();
  if (!p) return 3;
  if (p in PRIORITY_RANK) return PRIORITY_RANK[p];
  const n = /^p(\d+)$/.exec(p);
  return n ? Number(n[1]) + 1 : 3;
}

/** A root asking to be squashed: `merge_strategy=squash`, `merge_mode=squash` or `squash=required|true|yes`. */
export function wantsSquash(labels) {
  return labels.merge_strategy === "squash" || labels.merge_mode === "squash" || ["required", "true", "yes"].includes(String(labels.squash || "").toLowerCase());
}

/**
 * The batch: the best `maxBatch` candidates that may go now. A root with a
 * hold label, or stacked on a root (`stacks_on`) neither merged nor earlier
 * in this batch, waits.
 */
export function selectBatch(ready, maxBatch, board) {
  const batch = [];
  const deferred = [];
  for (const cand of ready) {
    if (batch.length >= maxBatch) break;
    const hold = HOLD_LABELS.find((k) => cand.labels[k]);
    if (hold) {
      deferred.push({ seq: cand.seq, branch: cand.labels.branch || null, reason: `held by ${hold}=${cand.labels[hold]}` });
      continue;
    }
    if (unreadableDependsOn(cand.labels)) {
      deferred.push({ seq: cand.seq, branch: cand.labels.branch || null, reason: `depends_on=${cand.labels.depends_on} is no #seq: set stacks_on=<seq>` });
      continue;
    }
    const on = stacksOn(cand.labels);
    if (on !== null && !batch.some((b) => b.seq === on)) {
      let status = null;
      try {
        status = board.readMessage(on)?.labels?.status ?? null;
      } catch {}
      if (status !== "merged") {
        deferred.push({ seq: cand.seq, branch: cand.labels.branch || null, reason: `stacks on #${on}, which is ${status || "unknown"}` });
        continue;
      }
    }
    batch.push(cand);
  }
  return { batch, deferred };
}

// ---------------------------------------------------------------------------
// Lane C-leaf, dynamic batch size, lookahead pre-flight

/** The core server and wire crates: their source, manifest or build script is never a leaf change. */
const CORE_CRATES = "hub|proto|record|sync|gateway|watchdog|files|git-confine|git-handoff|trigger-engine|macpkg|release";
const CORE_PATHS = [
  // Anything of a core crate but its integration tests: src/, Cargo.toml, build.rs, and what is compiled in (assets/, fixtures/, benches/, examples/).
  new RegExp(`^pill/crates/(${CORE_CRATES})/(?!tests/)`),
  /^pill\/Cargo\.(toml|lock)$/,
  /^Cargo\.(toml|lock)$/, // the upstream workspace's own manifest and lockfile
  /(^|\/)rust-toolchain(\.toml)?$/,
  /(^|\/)\.cargo\/config(\.toml)?$/,
  /^crates\//, // the upstream (Zeron) workspace
];

/**
 * Whether a branch's own changes (`files`, base...branch) may go by lane
 * C-leaf: something, and none of it in a core server/wire crate outside its
 * `tests/`, a workspace manifest or lockfile, or a toolchain setting. Integration manifests,
 * pill-plugin, office, tear-host, the clients, scripts, docs and the tests of
 * pill-hub and pill-record (`pill/crates/hub/tests/integrations/integrations_suggest.rs`)
 * are leaf.
 */
export function isLeafCandidate(files) {
  if (!Array.isArray(files) || files.length === 0) return false;
  return !files.some((f) => CORE_PATHS.some((re) => re.test(f)));
}

/** The paths a branch changes since it left `base` (`git diff base...sha`): what main did since is not its own. */
export function branchFiles(git, base, sha) {
  const res = git.try(["merge-base", base, sha]);
  const from = res.code === 0 && res.stdout.trim() ? res.stdout.trim() : base;
  return changedFiles(git, from, sha);
}

/** The shared hot paths a batch keeps small around: pill-hub's source and any Cargo.lock. */
export const isHotPath = (f) => f.startsWith("pill/crates/hub/src/") || /(^|\/)Cargo\.lock$/.test(f);

/**
 * The batch for lanes C and C-leaf: selectBatch's up to `maxBatch` (holds and
 * stacks honoured), cut to `hotMaxBatch` when two or more of them touch a hot
 * path (`hotPathMatcher`, default pill-hub's source and Cargo.lock) so a red
 * check bisects over few. `filesOf(cand)` gives a candidate's own changed
 * files (null when unknown: not hot); it is asked only when the batch is
 * larger than `hotMaxBatch`. Returns selectBatch's answer plus `cap`
 * ({ size, reason, hot[] } when cut, else null).
 */
export function selectDynamicBatch(ready, { maxBatch = DEFAULT_MAX_BATCH.C, hotMaxBatch = HOT_MAX_BATCH, hotPathMatcher = isHotPath, filesOf = null, git = null, base = null, board }) {
  const picked = selectBatch(ready, maxBatch, board);
  if (picked.batch.length <= hotMaxBatch) return { ...picked, cap: null };
  const files = filesOf || ((cand) => (git && base && cand.sha ? branchFiles(git, base, cand.sha) : null));
  const hot = [];
  for (const cand of picked.batch) {
    let list = null;
    try {
      list = files(cand);
    } catch {
      list = null;
    }
    if (Array.isArray(list) && list.some(hotPathMatcher)) hot.push(cand.seq);
  }
  if (hot.length < 2) return { ...picked, cap: null };
  return { batch: picked.batch.slice(0, hotMaxBatch), deferred: picked.deferred, cap: { size: hotMaxBatch, reason: `${hot.length} branches touch hot paths (pill/crates/hub/src/, Cargo.lock)`, hot } };
}

/** Whether `merge-tree` conflicts only in the generated roster/icons files, which the train writes again. */
function generatedOnlyConflict(git, mt) {
  return mt.conflicts.length > 0 && mt.conflicts.every((f) => GENERATED_PATHS.includes(f)) && hasPath(git, mt.tree, ROSTER_GEN);
}

/**
 * Lookahead pre-flight: each of `candidates` (the next ready roots beyond the
 * batch) is merged against `base` with `git merge-tree` alone. One that
 * already conflicts with main (a conflict only in the generated roster/icons
 * files aside) is ejected at once: by CAS from `ready` to `needs-rebase`
 * (never a root someone claimed meanwhile), with its conflicting files, and
 * its item let go of its merge-queue hold. Held roots and ones that cannot be
 * resolved are left to their batch. A dry run reports and changes nothing.
 * `resolved` (seq -> sha) is used and filled; `resolve(cand)` (default
 * resolveCandidate with a fetch) finds the rest. Returns { ejected[], checked }.
 */
export function preflightCandidates({ git, board, base, candidates, resolved = new Map(), opts = {}, log = () => {}, resolve: resolveFn = null }) {
  const out = { ejected: [], checked: 0 };
  const find = resolveFn || ((cand) => resolveCandidate(git, cand, { remote: opts.remote || "origin", fetch: true, timeoutMs: opts.gitTimeoutMs ?? 120_000, lane: opts.lane, hub: board }));
  for (const cand of candidates) {
    if (HOLD_LABELS.some((k) => cand.labels[k])) continue;
    if (unreadableDependsOn(cand.labels)) continue;
    // Stacked on a root not merged yet: it carries that root's commits, and its batch defers it (not at fault).
    const on = stacksOn(cand.labels);
    if (on !== null) {
      let status = null;
      try {
        status = board.readMessage(on)?.labels?.status ?? null;
      } catch {}
      if (status !== "merged") continue;
    }
    let sha = resolved.get(cand.seq);
    if (!sha) {
      let r;
      try {
        r = find(cand);
      } catch (err) {
        log(`preflight #${cand.seq}: ${err.message}`);
        continue;
      }
      if (!r?.ok) continue;
      sha = r.sha;
      resolved.set(cand.seq, sha);
    }
    let mt;
    let fine;
    try {
      if (isAncestor(git, sha, base)) continue;
      mt = mergeTree(git, base, sha);
      fine = mt.clean || generatedOnlyConflict(git, mt);
    } catch (err) {
      log(`preflight #${cand.seq}: ${err.message}`);
      continue;
    }
    out.checked++;
    if (fine) continue;
    const entry = { seq: cand.seq, branch: cand.labels.branch || null, item: cand.labels.item || null, kind: "conflict", reason: `conflicts with ${base.slice(0, 10)} (main), found by the lookahead pre-flight`, files: mt.conflicts, log: null };
    log(`preflight #${cand.seq} ${entry.branch}: conflicts with main [${mt.conflicts.join(", ")}]${opts.dryRun ? " (dry run: left as is)" : "; ejected"}`);
    if (!opts.dryRun) {
      const cond = { status: "ready" };
      if (cand.labels.lane) cond.lane = cand.labels.lane;
      // The commit checked here: a root re-pointed meanwhile is left for its next turn.
      if (cand.labels.commit) cond.commit = cand.labels.commit;
      const res = board.label(cand.seq, { if: cond, set: { status: "needs-rebase" } });
      if (!res.ok) {
        log(`preflight #${cand.seq}: not ejected (${res.error})`);
        continue;
      }
      board.reply(cand.seq, ejectBody(entry, {}));
      releaseHoldOf(board, entry.item, cand.seq, log);
    }
    out.ejected.push(entry);
  }
  return out;
}

/** Lets an ejected root's item go of its merge-queue hold, when the board can (CliBoard); never throws. */
export function releaseHoldOf(board, item, seq, log = () => {}) {
  if (!item || typeof board.releaseMergeHold !== "function") return null;
  try {
    const res = board.releaseMergeHold(item, seq);
    if (res?.released?.length) log(`#${seq}: ${item} no longer waits on ${res.released.join(", ")}`);
    else if (res && !res.ok) log(`#${seq}: merge-queue hold of ${item} not released: ${res.error}`);
    return res;
  } catch (err) {
    log(`#${seq}: merge-queue hold of ${item} not released: ${err.message}`);
    return { ok: false, error: err.message };
  }
}

const LEAF_CACHE_BASE = "\0base";
export const LEAF_CACHE_MAX = 500;

/**
 * Lane C roots lane C-leaf may take: each ready lane C root (best first, at
 * most `scan`) whose own changes since main are all leaf (isLeafCandidate).
 * Each is resolved as a batch would (`resolve`, default resolveCandidate with
 * a fetch); `cache` (key seq:commit:base) keeps the answer between polls. One
 * for another repository than `repo` (otherRepo) is left to lane C.
 * Returns the adopted posts, each with `adopted: true` and `sha`.
 */
export function adoptLeafCandidates({ git, posts, base, cache = new Map(), scan = 24, resolve: resolveFn = null, remote = "origin", timeoutMs = 120_000, lane = "C-leaf", hub = null, repo = null, log = () => {} }) {
  const find = resolveFn || ((cand) => resolveCandidate(git, cand, { remote, fetch: true, timeoutMs, lane, hub }));
  // Bounded: answers are for one main; a new main (or more than LEAF_CACHE_MAX of them) starts it again.
  if (cache.get(LEAF_CACHE_BASE) !== base || cache.size > LEAF_CACHE_MAX) {
    cache.clear();
    cache.set(LEAF_CACHE_BASE, base);
  }
  const out = [];
  for (const cand of sortCandidates(posts, "C").filter((c) => !otherRepo(c.labels, repo)).slice(0, scan)) {
    const key = `${cand.seq}:${cand.labels.commit || cand.labels.branch || ""}:${base}`;
    let hit = cache.get(key);
    if (!hit) {
      const r = find(cand);
      hit = r?.ok ? { sha: r.sha, leaf: isLeafCandidate(branchFiles(git, base, r.sha)) } : { sha: null, leaf: false };
      // A branch (no reviewed commit) may move, and a hub that did not answer may yet: only a reviewed commit's answer is kept.
      if (cand.labels.commit && !r?.retry) cache.set(key, hit);
      git.try(["update-ref", "-d", candidateRef(lane, cand.seq)]);
    }
    if (hit.leaf) {
      log(`#${cand.seq} ${cand.labels.branch || cand.labels.commit}: lane C, leaf-only; adopted by C-leaf`);
      out.push({ ...cand, labels: { ...cand.labels }, adopted: true, sha: hit.sha });
    }
  }
  return out;
}

/** Every message (thread roots and loose posts) in a `board.read` answer, however it is wrapped. */
export function messagesOf(answer) {
  const out = [];
  const walk = (node, depth) => {
    if (!node || typeof node !== "object" || depth > 6) return;
    if (Array.isArray(node)) {
      for (const each of node) walk(each, depth + 1);
      return;
    }
    if (typeof node.seq === "number" && (node.labels || node.body !== undefined)) out.push(node);
    for (const key of ["result", "answer", "output", "root", "threads", "posts", "messages", "replies_shown"]) {
      if (node[key] !== undefined) walk(node[key], depth + 1);
    }
  };
  walk(answer, 0);
  return out;
}

// ---------------------------------------------------------------------------
// Process helpers

/**
 * Runs a command to its end. `replaceEnv` runs it with `env` alone (else on
 * top of this process's). `group` puts it in its own process group, killed
 * whole when it times out or dies by a signal, so no build it started lives on.
 * `infra` says the command was killed (timeout, signal, exit >= 128): the
 * machine's failure, not the code's.
 */
export function run(cmd, args, { cwd, input, env, replaceEnv = false, timeoutMs, allowFail = true, group = false } = {}) {
  const res = spawnSync(cmd, args, {
    cwd,
    input,
    env: replaceEnv ? env : env ? { ...process.env, ...env } : process.env,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    timeout: timeoutMs,
    detached: group,
  });
  const timedOut = !!(res.error && res.error.code === "ETIMEDOUT");
  const signal = res.signal || null;
  if (group && res.pid && (timedOut || signal)) {
    try {
      process.kill(-res.pid, "SIGKILL");
    } catch {}
  }
  const code = res.status ?? (signal ? 128 + (osConstants.signals[signal] || 0) : 1);
  const out = { code, stdout: res.stdout || "", stderr: res.stderr || "", error: res.error, signal, timedOut, infra: timedOut || !!signal || code >= 128 };
  if (!allowFail && out.code !== 0) {
    throw new Error(`${cmd} ${args.join(" ")} failed (${out.code}): ${(out.stderr || out.stdout || String(res.error || "")).trim()}`);
  }
  return out;
}

const sleepSync = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

const VERIFY_ENV_EXACT = new Set(["PATH", "HOME", "USER", "LOGNAME", "TMPDIR", "TEMP", "TMP", "SHELL", "TERM", "LANG", "TZ", "CI", "RUSTFLAGS", "RUSTC_WRAPPER", "CC", "CXX", "AR", "PILL_E2E_BUILD_NODE"]);
const VERIFY_ENV_PREFIXES = ["LC_", "CARGO_", "RUSTUP_", "SCCACHE_", "PKG_CONFIG_", "NODE_", "NPM_CONFIG_", "npm_config_", "XDG_"];
// Even under an allowed prefix (CARGO_REGISTRY_TOKEN, NODE_AUTH_TOKEN, npm_config__authToken...).
const VERIFY_ENV_DENY = /TOKEN|SECRET|PASSW|CREDENTIAL|_AUTH|AUTH_|ASKPASS|API_KEY|PRIVATE_KEY/i;

/**
 * The environment queued branch code runs in (verification steps, npm ci,
 * the roster generator): toolchain and OS variables only, never the runner's
 * board token, push credentials or cloud and model keys. `extra` is added as is.
 */
export function buildVerifyEnv(baseEnv = process.env, extra = {}) {
  const env = {};
  for (const [k, v] of Object.entries(baseEnv)) {
    if (v === undefined) continue;
    if (!VERIFY_ENV_EXACT.has(k) && !VERIFY_ENV_PREFIXES.some((p) => k.startsWith(p))) continue;
    if (VERIFY_ENV_DENY.test(k)) continue;
    env[k] = v;
  }
  for (const [k, v] of Object.entries(extra)) if (v !== undefined && v !== null) env[k] = String(v);
  return env;
}

/** How long the loop waits after the same failure `streak` times in a row: doubling from the interval, at most 30 minutes. */
export function backoffMs(intervalMs, streak, capMs = 30 * 60_000) {
  return Math.min(capMs, intervalMs * 2 ** Math.min(Math.max(streak, 0), 16));
}

/** A git runner bound to one repository. `git(args)` throws on failure; `git.try(args)` never does. */
export function makeGit(repo, env = {}) {
  const how = (opts) => ({ cwd: opts.cwd || repo, input: opts.input, env: { ...env, ...opts.env }, timeoutMs: opts.timeoutMs });
  const git = (args, opts = {}) => run("git", args, { ...how(opts), allowFail: false }).stdout;
  git.try = (args, opts = {}) => run("git", args, how(opts));
  git.repo = repo;
  git.env = env;
  return git;
}

// ---------------------------------------------------------------------------
// Git plumbing

/**
 * `git.try` for a question whose "no" is an exit code: git's answer, whatever
 * its code. Throws when git never answered (it did not start, timed out or was
 * killed): `run` gives a failed start code 1 too, which would read as "no".
 */
export function askGit(git, args, opts) {
  const res = git.try(args, opts);
  if (res.error || res.signal) throw new Error(`git ${args.join(" ")} failed: ${(res.stderr || String(res.error || `killed by ${res.signal}`)).trim()}`);
  return res;
}

/** `git merge-tree --write-tree` of two commits: the tree, and the conflicted paths when it is not clean. */
export function mergeTree(git, ours, theirs) {
  const res = askGit(git, ["merge-tree", "--write-tree", "--name-only", "--no-messages", ours, theirs]);
  if (res.code !== 0 && res.code !== 1) throw new Error(`git merge-tree ${ours} ${theirs} failed: ${res.stderr.trim()}`);
  const lines = res.stdout.split("\n");
  const tree = lines[0].trim();
  if (!/^[0-9a-f]{40,64}$/.test(tree)) throw new Error(`git merge-tree gave no tree: ${res.stdout.slice(0, 200)} ${res.stderr.trim()}`);
  const conflicts = [];
  if (res.code === 1) {
    for (const line of lines.slice(1)) {
      if (!line.trim()) break;
      if (!conflicts.includes(line.trim())) conflicts.push(line.trim());
    }
  }
  return { clean: res.code === 0, tree, conflicts };
}

/** The commit `ref` names, or null when there is none here. Throws when git never answered (askGit): that says nothing about `ref`. */
export function revParse(git, ref) {
  const res = askGit(git, ["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]);
  return res.code === 0 ? res.stdout.trim() : null;
}

/** Whether `a` is in `b`'s history. Throws when git never answered (askGit). */
export function isAncestor(git, a, b) {
  return askGit(git, ["merge-base", "--is-ancestor", a, b]).code === 0;
}

/**
 * Whether two commits share one in their histories: git refuses to merge two
 * that do not. Throws when git fails, and on a shallow checkout that shows
 * none (what they share may be below the cut: never blamed on the branch).
 */
export function sharesHistory(git, a, b) {
  const res = askGit(git, ["merge-base", a, b]);
  if (res.code === 0) return true;
  if (res.code !== 1) throw new Error(`git merge-base ${a} ${b} failed: ${res.stderr.trim()}`);
  if (git(["rev-parse", "--is-shallow-repository"]).trim() === "true") throw new Error(`${a} and ${b} share no commit in this shallow checkout: fetch its full history (git fetch --unshallow)`);
  return false;
}

export function changedFiles(git, from, to) {
  if (from === to) return [];
  return git(["diff", "--name-only", "--no-renames", from, to]).split("\n").map((s) => s.trim()).filter(Boolean);
}

/** Derives that read doc comments: a changed one changes what is compiled (a JSON Schema's or a CLI's help text). */
const DOC_READING_DERIVE = /\bderive\s*\([^)]*\b(?:JsonSchema|ToSchema|Parser|Args|Subcommand|ValueEnum)\b/;

/**
 * Rust source without its comments, each run of white space one space: equal
 * for two versions of a file exactly when only comments or layout differ.
 * Strings (raw ones too) and char literals are kept as they are, so a `//`
 * inside one is never taken for a comment.
 */
export function rustWithoutComments(text) {
  let out = "";
  let i = 0;
  // Whether `out` ends in white space, kept here: asking the growing string itself copies all of it, each time.
  let spaced = true;
  const gap = () => {
    if (!spaced) out += " ";
    spaced = true;
  };
  while (i < text.length) {
    const two = text.slice(i, i + 2);
    if (two === "//") {
      const end = text.indexOf("\n", i);
      i = end < 0 ? text.length : end;
      gap();
    } else if (two === "/*") {
      let depth = 1;
      for (i += 2; i < text.length && depth > 0; ) {
        const at = text.slice(i, i + 2);
        if (at === "/*") depth++;
        else if (at === "*/") depth--;
        i += at === "/*" || at === "*/" ? 2 : 1;
      }
      gap();
    } else if (/\s/.test(text[i])) {
      i++;
      gap();
    } else {
      // A word whole, so the `r` of a raw string is told from the end of a name; then what literal it opens, if any.
      const word = /^(?:[A-Za-z_]\w*|\d\w*)/.exec(text.slice(i, i + 256))?.[0] ?? "";
      const at = i + word.length;
      let end = word ? at : i + 1;
      const hashes = /^(?:b|c)?r$/.test(word) ? /^(#*)"/.exec(text.slice(at, at + 256)) : null;
      if (hashes) {
        const close = text.indexOf(`"${hashes[1]}`, at + hashes[0].length);
        end = close < 0 ? text.length : close + 1 + hashes[1].length;
      } else if (text[at] === '"' && (word === "" || word === "b" || word === "c")) {
        for (end = at + 1; end < text.length && text[end] !== '"'; end++) if (text[end] === "\\") end++;
        end++;
      } else if (text[at] === "'" && (word === "" || word === "b")) {
        // A char literal (`'x'`, `'\n'`, `'"'`), not a lifetime (`'a`).
        const char = /^'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|[^])|[^\\'])'/u.exec(text.slice(at, at + 16));
        end = at + (char ? char[0].length : 1);
      }
      out += text.slice(i, end);
      spaced = false;
      i = end;
    }
  }
  return out.trim();
}

/**
 * The `.rs` files of `files` whose only changes from `from` to `to` are
 * comments (`///`, `//!`, `//`, blocks) or layout, none of them read by a
 * derive. Added and deleted files never are.
 */
export function docOnlyRust(git, from, to, files) {
  if (from === to) return [];
  const show = (rev, file) => {
    const res = git.try(["cat-file", "blob", `${rev}:${file}`]);
    return res.code === 0 ? res.stdout : null;
  };
  return files.filter((file) => {
    if (!file.endsWith(".rs")) return false;
    const was = show(from, file);
    const is = was === null ? null : show(to, file);
    return is !== null && !DOC_READING_DERIVE.test(is) && rustWithoutComments(was) === rustWithoutComments(is);
  });
}

function identityEnv(git) {
  const name = git.try(["config", "user.name"]).stdout.trim();
  const email = git.try(["config", "user.email"]).stdout.trim();
  const env = {};
  if (!process.env.GIT_AUTHOR_NAME && !name) env.GIT_AUTHOR_NAME = "pill-merge-train";
  if (!process.env.GIT_AUTHOR_EMAIL && !email) env.GIT_AUTHOR_EMAIL = "merge-train@pill.dev";
  if (!process.env.GIT_COMMITTER_NAME && !name) env.GIT_COMMITTER_NAME = env.GIT_AUTHOR_NAME || name;
  if (!process.env.GIT_COMMITTER_EMAIL && !email) env.GIT_COMMITTER_EMAIL = env.GIT_AUTHOR_EMAIL || email;
  return env;
}

// ---------------------------------------------------------------------------
// AI attribution

/** wip-common.sh: the one definition of an AI commit trailer and an AI author or committer (wip-push.sh, the hub's branch_push). */
export const WIP_COMMON = resolve(dirname(fileURLToPath(import.meta.url)), "wip-common.sh");
// pipefail: a git log that fails (a bad range) is an error, never a clean answer.
const AI_SCAN = `set -o pipefail
. "$1" || exit 2
wip_ai_trailers "$2" | sed 's/^/trailer /' || exit 3
wip_ai_identities "$2" | sed 's/^/identity /' || exit 3`;

/**
 * The AI attribution on the commits of `range` (`<from>..<to>`), by
 * wip-common.sh's own wip_ai_trailers and wip_ai_identities:
 * `[{ kind: "trailer"|"identity", commit: <sha12>, text }]`, empty when
 * clean. A scan that cannot run throws (fails closed).
 */
export function aiAttribution(git, range) {
  const res = run("bash", ["-c", AI_SCAN, "pill-merge-train", WIP_COMMON, range], { cwd: git.repo, env: git.env });
  if (res.code !== 0) throw new Error(`AI attribution check of ${range} failed (${res.code}): ${(res.stderr || res.stdout || String(res.error || "")).trim()}`);
  return res.stdout
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [kind, commit] = line.split(" ", 2);
      return { kind, commit, text: line.slice(kind.length + commit.length + 2) };
    });
}

const AI_REWRITE = `set -o pipefail
. "$1" || exit 2
trailers="$(wip_ai_trailers "$2..$3")" || exit 3
identities="$(wip_ai_identities "$2..$3")" || exit 3
wip_rewrite_advice "$2" origin/main "$3" "$trailers" "$identities"`;

/**
 * How to rewrite the commits aiAttribution finds in `<base>..<head>`, by
 * wip-common.sh's own wip_rewrite_advice: one numbered step a line. Of two
 * that share no commit, whatever it finds: how to replay the branch onto main.
 */
export function aiRewriteAdvice(git, base, head) {
  const res = run("bash", ["-c", AI_REWRITE, "pill-merge-train", WIP_COMMON, base, head], { cwd: git.repo, env: git.env });
  if (res.code !== 0) throw new Error(`AI attribution advice for ${base}..${head} failed (${res.code}): ${(res.stderr || res.stdout || String(res.error || "")).trim()}`);
  return res.stdout.split("\n").filter(Boolean);
}

/** wip-common.sh's AI author/committer test over `<role> <name> <email>` lines on stdin: prints the AI ones as `<role>: <name> <email>`. */
const AI_IDENTITY_SCAN = `set -o pipefail
. "$1" || exit 2
WIP_RE="$WIP_AI_IDENTITY_RE" LC_ALL=C awk '
  BEGIN { re = ENVIRON["WIP_RE"] }
  { who = substr($0, length($1) + 2); if (tolower(who) ~ re) print $1 ": " who }' || exit 3`;

/**
 * The runner's own git identity, as its commits (merge, squash, roster) would
 * carry it (`git var` under identityEnv, so GIT_AUTHOR_* and GIT_COMMITTER_*
 * override user.name and user.email), checked against wip-common.sh's AI
 * author or committer: `[{ kind: "identity", commit: "runner", text }]`,
 * empty when clean. A check that cannot run throws (fails closed).
 */
export function runnerAiIdentity(git) {
  const env = identityEnv(git);
  const lines = [];
  for (const [role, v] of [["author", "GIT_AUTHOR_IDENT"], ["committer", "GIT_COMMITTER_IDENT"]]) {
    const res = git.try(["var", v], { env });
    if (res.code !== 0) throw new Error(`git var ${v} failed (${res.code}): ${(res.stderr || res.stdout).trim()}`);
    // `Name <email> <epoch> <tz>`: the identity alone.
    lines.push(`${role} ${res.stdout.trim().replace(/\s+\d+\s+[-+]\d{4}$/, "")}`);
  }
  const res = run("bash", ["-c", AI_IDENTITY_SCAN, "pill-merge-train", WIP_COMMON], { cwd: git.repo, env: git.env, input: `${lines.join("\n")}\n` });
  if (res.code !== 0) throw new Error(`AI identity check of the runner failed (${res.code}): ${(res.stderr || res.stdout || String(res.error || "")).trim()}`);
  return res.stdout
    .split("\n")
    .filter(Boolean)
    .map((text) => ({ kind: "identity", commit: "runner", text }));
}

/**
 * The step of an `ai-attribution` stop. Fixed text: main()'s backoff keys on
 * it, so the same hit again backs off (the range and findings go in the tail).
 */
export const AI_GUARD_STEP = "AI attribution guard (check the runner's git identity: user.name and user.email, or GIT_AUTHOR_* and GIT_COMMITTER_* in its environment)";

/** One line naming what `found` holds: how many AI trailers, and how many AI authors or committers. */
export function aiSummary(found) {
  const n = (kind) => found.filter((f) => f.kind === kind).length;
  const parts = [];
  if (n("trailer")) parts.push(`${n("trailer")} AI commit trailer${n("trailer") === 1 ? "" : "s"}`);
  if (n("identity")) parts.push(`${n("identity")} AI author${n("identity") === 1 ? "" : "s"} or committer${n("identity") === 1 ? "" : "s"}`);
  return parts.join(" and ");
}

export function commitTree(git, tree, parents, message) {
  const args = ["commit-tree", tree];
  for (const p of parents) args.push("-p", p);
  return git(args, { input: message, env: identityEnv(git) }).trim();
}

/**
 * Fetches `refs/heads/<name>` from the remote into a private ref: { sha },
 * null when the remote has no such branch, or { retry: true, reason } when the
 * remote never said so. A failed fetch does not: it exits 128 for a branch
 * that is not there and for a host it cannot reach alike, so `git ls-remote
 * --exit-code` is asked, which exits 2 for the first alone. It reads the name
 * as a pattern (`fix/*` is any branch under fix/), so a name git allows no
 * branch is never asked about: the remote has none. Not thrown: a slow remote
 * is not to stop the whole batch.
 */
function fetchBranch(git, remote, name, into, timeoutMs) {
  const args = ["fetch", "--no-tags", "--quiet", remote, `+refs/heads/${name}:${into}`];
  const unanswered = (reason) => ({ sha: null, retry: true, reason });
  let res;
  try {
    res = askGit(git, args, { timeoutMs });
    if (res.code !== 0 && askGit(git, ["check-ref-format", `refs/heads/${name}`]).code === 1) return { sha: null };
  } catch (err) {
    return unanswered(err.message);
  }
  if (res.code === 0) return { sha: revParse(git, into) };
  const listed = git.try(["ls-remote", "--exit-code", remote, `refs/heads/${name}`], { timeoutMs });
  if (listed.code === 2) return { sha: null };
  return unanswered(`git ${args.join(" ")} failed: ${res.stderr.trim()}`);
}

/** Where a root's branch is fetched to: per lane, so lanes running at once never delete each other's refs. */
export function candidateRef(lane, seq) {
  return `refs/merge-train/${lane || "default"}/${seq}`;
}

/** Whether a root's code is published on the hub alone: a `handoff=gho_...`, or `pushed=no`. */
export function isHubHandoff(labels) {
  return /^gho_[0-9A-Za-z]+$/.test(labels?.handoff || "") || String(labels?.pushed || "").toLowerCase() === "no";
}

/** Where the hub lands a handoff before candidateRef has it (`branch_fetch` writes only under refs/pill/handoffs/ and refs/heads/). */
function handoffRef(lane, seq) {
  return `refs/pill/handoffs/merge-train/${lane || "default"}/${seq}`;
}

/**
 * A hub-only root's commit, fetched with `hub.fetchHandoff` onto candidateRef:
 * { ok: true, sha, from } or { ok: false, reason, mismatch?, retry? }.
 * `mismatch`: the handoff is not at the reviewed `commit`. `retry`: the hub
 * did not say it never will (HANDOFF_GONE), so the branch is not at fault.
 */
function fetchHandoff(git, cand, { hub, lane }) {
  const { branch, commit, handoff } = cand.labels;
  const id = /^gho_/.test(handoff || "") ? handoff : null;
  const what = id ? `handoff ${id}` : `the hub's handoff of ${branch || commit}`;
  if (typeof hub?.fetchHandoff !== "function") return { ok: false, retry: true, reason: `${what} can only be fetched through the hub, which this run does not reach` };
  const ref = handoffRef(lane, cand.seq);
  const got = hub.fetchHandoff({ handoff: id, branch: branch || null, commit: commit || null, folder: git.repo, ref });
  try {
    if (!got.ok) return { ok: false, retry: !got.gone, reason: `${what} was not fetched: ${got.error}` };
    const landed = revParse(git, ref);
    if (!landed || landed !== got.commit) return { ok: false, retry: true, reason: `${what} landed at ${landed || "nothing"}, not the ${got.commit} the hub said` };
    if (commit && !landed.startsWith(String(commit).toLowerCase())) {
      return { ok: false, mismatch: true, reason: `${what} is at ${landed.slice(0, 10)}, not the reviewed commit ${commit}` };
    }
    git(["update-ref", candidateRef(lane, cand.seq), landed]);
    return { ok: true, sha: landed, from: what };
  } finally {
    git.try(["update-ref", "-d", ref]);
  }
}

/**
 * Where a candidate's code is. The reviewed `commit` label is the authority:
 * a branch that moved past it is merged at the reviewed commit, and a
 * reviewed commit that cannot be found is never replaced by an unreviewed
 * head. A hub-only root (isHubHandoff) comes from `hub` (CliBoard's
 * fetchHandoff) unless its reviewed commit is here already; that commit, when
 * the hub does not give it, is looked for as any other. Returns { ok: true, sha, from, notes }
 * or { ok: false, reason, retry? }; `retry` says the hub, or a remote that
 * never answered, is why and not the branch, so the root is put back to ready
 * and never ejected. Where the hub was asked, its answer alone decides that: a
 * handoff it refused for good is ejected whether or not the remote answers.
 */
export function resolveCandidate(git, cand, { remote, fetch = true, timeoutMs = 120_000, lane = null, hub = null }) {
  const labels = cand.labels || {};
  const branch = labels.branch || "";
  const notes = [];
  let unfetched = null;
  let unanswered = null;
  if (fetch && isHubHandoff(labels)) {
    const here = /^[0-9a-f]{40}$/.test(labels.commit || "") ? revParse(git, labels.commit) : null;
    if (here) return { ok: true, sha: here, from: "commit label", notes };
    const got = fetchHandoff(git, cand, { hub, lane });
    if (got.ok) return { ok: true, sha: got.sha, from: got.from, notes };
    if (got.mismatch) return { ok: false, reason: got.reason };
    // With no reviewed commit to hold it to, another head of that name (an older local one) would merge in its place.
    if (!labels.commit) return { ok: false, reason: got.reason, ...(got.retry ? { retry: true } : {}) };
    unfetched = got;
  }
  const missing = (reason) => {
    // The hub's answer first: it decides `retry`.
    const why = [unfetched, unanswered].filter(Boolean);
    return { ok: false, reason: [reason, ...why.map((w) => w.reason)].join("; "), ...(why[0]?.retry ? { retry: true } : {}) };
  };
  let head = null;
  let from = null;
  if (branch) {
    const names = [branch];
    if (!branch.startsWith("wip/")) names.push(`wip/${branch}`);
    if (fetch) {
      for (const name of names) {
        const got = fetchBranch(git, remote, name, candidateRef(lane, cand.seq), timeoutMs);
        if (got.retry) unanswered = got;
        head = got.sha;
        if (head) {
          from = `${remote}/${name}`;
          break;
        }
      }
      // As with a handoff: no reviewed commit to hold another head (an older local one, the other name's) to.
      if (unanswered && !labels.commit) return { ok: false, retry: true, reason: `branch ${branch} was not fetched: ${unanswered.reason}` };
    }
    if (!head) {
      for (const ref of [`refs/heads/${branch}`, ...names.map((n) => `refs/remotes/${remote}/${n}`)]) {
        head = revParse(git, ref);
        if (head) {
          from = ref;
          break;
        }
      }
    }
  }
  if (labels.commit) {
    const reviewed = revParse(git, labels.commit);
    if (!reviewed) {
      return missing(`reviewed commit ${labels.commit} was not found${head ? ` (branch ${branch} is at ${head.slice(0, 10)})` : ""}`);
    }
    if (head && head !== reviewed) {
      notes.push(
        isAncestor(git, reviewed, head)
          ? `branch ${branch} moved past the reviewed commit; merging the reviewed ${reviewed.slice(0, 10)}, not ${head.slice(0, 10)}`
          : `branch ${branch} (${head.slice(0, 10)}) no longer holds the reviewed commit; merging the reviewed ${reviewed.slice(0, 10)}`,
      );
    }
    return { ok: true, sha: reviewed, from: from || "commit label", notes };
  }
  if (!head) return missing(`branch ${branch} was found neither on ${remote} (as ${branch} or wip/${branch}) nor locally`);
  return { ok: true, sha: head, from, notes };
}

/**
 * Stacks candidates on `base`, one merge commit each. Clean ones go on; a
 * conflicting one, one with AI attribution or one that shares no commit with
 * `base` is ejected. `resolved` maps seq -> sha.
 */
export function stackBranches(git, base, cands, resolved, { lane } = {}) {
  let tip = base;
  const merged = [];
  const ejected = [];
  // Stacked on a root ejected in this pass: it carries that root's commits, so it is set aside (to wait), not tried.
  const waiting = [];
  const out = new Set();
  let rosterConflict = false;
  for (const cand of cands) {
    const on = stacksOn(cand.labels);
    if (on !== null && out.has(on)) {
      waiting.push({ cand, on });
      out.add(cand.seq);
      continue;
    }
    const sha = resolved.get(cand.seq);
    const branch = cand.labels.branch || sha.slice(0, 10);
    if (isAncestor(git, sha, tip)) {
      merged.push({ cand, sha, mergeCommit: tip, files: [], already: true });
      continue;
    }
    // Before any merge-tree, which fails on one. Against `base`, which every tip is built on. Its AI attribution is
    // not listed: on a history that is not main's, most of it may not be the author's (the hub says it alone too).
    if (!sharesHistory(git, base, sha)) {
      out.add(cand.seq);
      ejected.push({
        cand,
        sha,
        kind: "unrelated-history",
        files: [],
        rewrite: aiRewriteAdvice(git, base, sha),
        reason: `shares no commit with ${base.slice(0, 10)} (main), so git cannot merge it`,
      });
      continue;
    }
    const mt = mergeTree(git, tip, sha);
    if (mt.clean && mt.tree === treeOf(git, tip)) {
      // Everything it changes is on main already (squashed or cherry-picked by hand): nothing to add.
      merged.push({ cand, sha, mergeCommit: tip, files: [], already: true });
      continue;
    }
    // Nothing AI-attributed reaches main, squashed (its message) or merged (its commits as a parent).
    const ai = aiAttribution(git, `${tip}..${sha}`);
    if (ai.length > 0) {
      out.add(cand.seq);
      ejected.push({
        cand,
        sha,
        kind: "ai-attribution",
        files: [],
        findings: ai.map((f) => `${f.commit} ${f.text}`),
        rewrite: aiRewriteAdvice(git, tip, sha),
        reason: `carries AI attribution (${aiSummary(ai)}); re-cut it cleanly without AI attribution (CONTRIBUTING.md, \`no_ai_attribution\`)`,
      });
      continue;
    }
    let soft = false;
    let tree = mt.tree;
    if (!mt.clean) {
      const generatedOnly = mt.conflicts.length > 0 && mt.conflicts.every((f) => GENERATED_PATHS.includes(f));
      if (generatedOnly && hasPath(git, mt.tree, ROSTER_GEN)) {
        // Written again from the plugins at the stack's tip; until then this commit keeps the tip's copy of each
        // conflicted one, so no conflict marker ever enters a commit.
        soft = true;
        rosterConflict = true;
        for (const path of mt.conflicts) tree = replacePath(git, tree, tip, path);
      } else {
        // Against main itself, or only against what this batch stacked before it: the author needs to know which.
        const withMain = tip === base ? mt : mergeTree(git, base, sha);
        out.add(cand.seq);
        ejected.push({
          cand,
          sha,
          kind: "conflict",
          files: withMain.clean ? mt.conflicts : withMain.conflicts,
          reason: withMain.clean ? `conflicts with the branches stacked before it in this batch` : `conflicts with ${base.slice(0, 10)} (main)`,
        });
        continue;
      }
    }
    const item = cand.labels.item ? `, item ${cand.labels.item}` : "";
    const trailer = `merge-train: lane ${lane || "?"}${item}, reviewed ${sha.slice(0, 10)} (#${cand.seq})`;
    const squash = wantsSquash(cand.labels);
    const message = squash ? `${squashMessage(git, tip, sha).trimEnd()}\n\n${trailer}\n` : `Merge branch '${branch}' (#${cand.seq})\n\n${trailer}\n`;
    const commit = commitTree(git, tree, squash ? [tip] : [tip, sha], message);
    merged.push({ cand, sha, mergeCommit: commit, files: changedFiles(git, tip, commit), rosterConflict: soft, squash });
    tip = commit;
  }
  return { tip, merged, ejected, waiting, rosterConflict };
}

/**
 * What `git ls-tree` lists for `path` in `treeish`, as { type, name }: its own
 * entry, or with a trailing "/" what is in that folder. None when it is not
 * there. Throws when git fails in any way: ls-tree exits 0 for a path that is
 * not there, where cat-file exits 128 for that and for a repository it cannot
 * read alike.
 */
function treeEntries(git, treeish, path) {
  const at = normalize(path);
  if (isAbsolute(at) || at === ".." || at.startsWith("../")) return []; // in no tree, and ls-tree fails on it
  const args = ["ls-tree", "-z", "--full-tree", treeish, "--", at];
  const res = askGit(git, args, { env: { GIT_LITERAL_PATHSPECS: "1" } });
  if (res.code !== 0) throw new Error(`git ${args.join(" ")} failed: ${res.stderr.trim()}`);
  return res.stdout
    .split("\0")
    .filter(Boolean)
    .map((line) => {
      const tab = line.indexOf("\t");
      return { type: line.slice(0, tab).split(" ")[1], name: line.slice(tab + 1) };
    });
}

/** Whether `treeish` has `path`. Throws when git fails (treeEntries). */
export function hasPath(git, treeish, path) {
  return treeEntries(git, treeish, path).length > 0;
}

/** `tree` with `path` as it is in `from` (or without it when `from` has none), via a private index. */
export function replacePath(git, tree, from, path) {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-index-"));
  const env = { GIT_INDEX_FILE: join(dir, "index") };
  try {
    git(["read-tree", tree], { env });
    const entry = git(["ls-tree", from, "--", path]).trim();
    if (entry) {
      const [mode, , blob] = entry.split("\t")[0].split(" ");
      git(["update-index", "--cacheinfo", `${mode},${blob},${path}`], { env });
    } else {
      git(["update-index", "--force-remove", "--", path], { env });
    }
    return git(["write-tree"], { env }).trim();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

export function treeOf(git, commit) {
  return git(["rev-parse", `${commit}^{tree}`]).trim();
}

/**
 * A squash's message: the branch's one commit message, or the first subject
 * with every subject listed. Taken as it is: a branch with an AI trailer on
 * any commit never gets here (stackBranches ejects it first), and the push
 * checks the stack again.
 */
export function squashMessage(git, onto, sha) {
  const base = git(["merge-base", onto, sha]).trim();
  const out = git(["log", "--reverse", "--format=%x1e%B", `${base}..${sha}`]);
  const messages = out.split("\x1e").map((m) => m.trim()).filter(Boolean);
  if (messages.length === 0) return `Squash ${sha.slice(0, 10)}`;
  if (messages.length === 1) return messages[0];
  const subjects = messages.map((m) => m.split("\n")[0]);
  return `${subjects[0]}\n\n${subjects.map((s) => `* ${s}`).join("\n")}`;
}

/** Whether a change is the integrations' to check and regenerate: a manifest under them, a brand's mark, or the roster generator itself. */
export function touchesIntegrations(files) {
  return files.some((f) => f.startsWith(INTEGRATIONS_PREFIX) || f.startsWith(BRAND_ICONS_PREFIX) || f === ROSTER_GEN);
}

// ---------------------------------------------------------------------------
// Worktree

/** A throwaway detached worktree; `checkout(sha)` moves it, `dispose()` removes it. */
export function makeWorktree(git, logDir) {
  let dir = null;
  return {
    get dir() {
      return dir;
    },
    checkout(sha) {
      if (!dir) {
        dir = mkdtempSync(join(logDir || tmpdir(), "wt-"));
        rmSync(dir, { recursive: true, force: true });
        git(["worktree", "add", "--detach", "--quiet", dir, sha]);
      } else {
        git(["checkout", "--detach", "--force", "--quiet", sha], { cwd: dir });
        git(["clean", "-fdq", "-e", "node_modules"], { cwd: dir });
      }
      return dir;
    },
    dispose() {
      if (!dir) return;
      git.try(["worktree", "remove", "--force", dir]);
      rmSync(dir, { recursive: true, force: true });
      git.try(["worktree", "prune"]);
      dir = null;
    },
  };
}

/** Writes roster.gen.ts and icons.gen.ts again on the stack and commits what changed; the new tip. */
export function regenerateRoster(git, worktree, tip, log = () => {}) {
  const dir = worktree.checkout(tip);
  if (!existsSync(join(dir, ROSTER_GEN))) {
    log(`roster: ${ROSTER_GEN} is not in the tree; left as it is`);
    return tip;
  }
  const res = run(process.execPath, [ROSTER_GEN], { cwd: dir, timeoutMs: 120_000, env: buildVerifyEnv(process.env, { CI: "1" }), replaceEnv: true, group: true });
  if (res.code !== 0) throw new Error(`roster regeneration failed: ${(res.stderr || res.stdout).trim()}`);
  const marked = leftoverMarkers(dir);
  if (marked.length > 0) throw new Error(markersMessage(marked));
  const changed = GENERATED_PATHS.filter((path) => git(["status", "--porcelain", "--", path], { cwd: dir }).trim());
  if (changed.length === 0) {
    log("roster: roster.gen.ts and icons.gen.ts already match the plugins");
    return tip;
  }
  git(["add", "--", ...changed], { cwd: dir });
  const tree = git(["write-tree"], { cwd: dir }).trim();
  const names = changed.map((path) => path.slice(path.lastIndexOf("/") + 1)).join(" and ");
  const commit = commitTree(git, tree, [tip], `chore(integrations): regenerate ${names}\n\nWritten by pill-merge-train from pill/plugins/integrations/*/{pill-plugin.json,icon.svg}.\n`);
  log(`roster: regenerated ${names} in ${commit.slice(0, 10)}`);
  return commit;
}

/**
 * Whether the roster generator runs cleanly on `commit`: main's own check
 * before a roster failure is blamed on a branch. Clean is what
 * regenerateRoster asks for: exit 0, and no conflict marker left in a
 * generated file (one the generator did not write again stays as committed).
 */
export function rosterRunsOn(worktree, commit) {
  const dir = worktree.checkout(commit);
  if (!existsSync(join(dir, ROSTER_GEN))) return { ok: true };
  const res = run(process.execPath, [ROSTER_GEN], { cwd: dir, timeoutMs: 120_000, env: buildVerifyEnv(process.env, { CI: "1" }), replaceEnv: true, group: true });
  if (res.code !== 0) return { ok: false, tail: tail(`${res.stdout}${res.stderr}`), infra: res.infra };
  const marked = leftoverMarkers(dir);
  return marked.length > 0 ? { ok: false, tail: markersMessage(marked) } : { ok: true };
}

/** The generated files in the worktree `dir` that hold a conflict marker line (`<<<<<<<` or `>>>>>>>`). */
export function leftoverMarkers(dir) {
  return GENERATED_PATHS.filter((path) => {
    const full = join(dir, path);
    return existsSync(full) && /^(<{7}|>{7})( |$)/m.test(readFileSync(full, "utf8"));
  });
}

function markersMessage(paths) {
  return `roster regeneration left conflict markers in ${paths.join(" and ")}`;
}

/**
 * The roster guard (`--roster-guard`): what a merge made any way but by this
 * train (a batch stacked by hand, a patch applied in a sandbox) runs before
 * main-push, so roster.gen.ts and icons.gen.ts never reach main behind the
 * plugins on any lane. It regenerates both on `tip` as a batch does
 * (regenerateRoster: the same commit, the same conflict-marker check) and
 * says what it found:
 *   clean          both already match the plugins at `tip`
 *   no-generator   `tip` has no roster generator
 *   drift          they do not match: `commit` is `tip` with them written again
 *   error          the generator failed or left a conflict marker, a
 *                  checkout failed, or git did not say whether `tip` has the
 *                  generator. One that fails once the drift is known
 *                  still gives it: `commit` and `generated` are the drift's,
 *                  `checks` is empty (never planned)
 * Always run, not only when base..tip touched the integrations (`touched`):
 * a run is seconds (the generator and the plan both read one checkout, with no
 * git process a file), and it catches a drift main already carries from an
 * earlier hand merge. Such a drift is healed by running
 * `--roster-guard --fix` on the next merge, or by the next lane run whose
 * batch touches the integrations. `inherited` (`!touched`) is a path
 * heuristic: base..tip changed no integration or generated file, so the drift
 * most likely came in before `base`. `checks`: what the train would run on
 * what main would gain, base..`commit` (planVerification: name, cwd, cmd), for
 * whoever made the merge to hold their own receipts to; the guard runs none of
 * them.
 */
export function rosterGuard({ git, worktree, base, tip, log = () => {} }) {
  const mergeBase = askGit(git, ["merge-base", base, tip]);
  const from = mergeBase.code === 0 ? mergeBase.stdout.trim() : revParse(git, base) || base;
  const files = changedFiles(git, from, tip);
  const touched = touchesIntegrations(files) || files.some((f) => GENERATED_PATHS.includes(f));
  const out = { base: from, tip, touched, files: files.filter((f) => touchesIntegrations([f]) || GENERATED_PATHS.includes(f)) };
  // Read from the worktree, checked out anew: the generator leaves it unlike the commit it was run on.
  const checksAt = (commit) => planVerification(changedFiles(git, from, commit), treeFs(worktree.checkout(commit))).map(({ name, cwd, cmd }) => ({ name, cwd, cmd }));
  let commit = tip;
  let generated = [];
  let checks = []; // those of base..`commit`; none known when its checkout fails: that is the error
  try {
    checks = checksAt(tip);
    if (!hasPath(git, tip, ROSTER_GEN)) return { ...out, ok: true, status: "no-generator", commit, generated, checks };
    commit = regenerateRoster(git, worktree, tip, log);
    if (commit === tip) return { ...out, ok: true, status: "clean", commit, generated, checks };
    checks = [];
    generated = changedFiles(git, tip, commit);
    checks = checksAt(commit);
  } catch (err) {
    return { ...out, ok: false, status: "error", error: err.message, commit, generated, checks };
  }
  return { ...out, ok: false, status: "drift", inherited: !touched, commit, generated, checks };
}

/**
 * `--roster-guard --fix`: moves `ref` (HEAD, or a local branch) from `from`
 * to the guard's commit, a fast-forward. HEAD moves with the checkout
 * (`merge --ff-only`, so a dirty file in the way stops it, nothing lost); a
 * branch not checked out moves by compare-and-set. Anything else (a remote
 * ref, a tag, a bare commit) is left for the caller: `{ moved: false }`, as
 * is one git did not answer about (`why` says so).
 */
export function advanceRef(git, ref, from, to) {
  try {
    return moveRef(git, ref, from, to);
  } catch (err) {
    return { moved: false, why: err.message };
  }
}

function moveRef(git, ref, from, to) {
  if (ref === "HEAD") {
    if (revParse(git, "HEAD") !== from) return { moved: false, why: "HEAD is not the commit the guard checked" };
    const res = git.try(["merge", "--ff-only", "--quiet", to]);
    return res.code === 0 ? { moved: true, ref: "HEAD" } : { moved: false, why: (res.stderr || res.stdout).trim() };
  }
  const full = askGit(git, ["rev-parse", "--verify", "--quiet", "--symbolic-full-name", ref]).stdout.trim();
  if (!full.startsWith("refs/heads/")) return { moved: false, why: `${ref} is not a local branch` };
  const current = askGit(git, ["symbolic-ref", "--quiet", "HEAD"]).stdout.trim();
  if (current === full) return moveRef(git, "HEAD", from, to);
  // Checked out in another linked worktree: moving the ref under it would leave
  // that checkout's index and files at `from`, a silent staged revert of the
  // regenerated files there. Refuse; the caller names the fixed commit.
  const elsewhere = worktreeHolding(git, full);
  if (elsewhere) return { moved: false, why: `${ref} is checked out in ${elsewhere}` };
  const res = git.try(["update-ref", full, to, from]);
  return res.code === 0 ? { moved: true, ref: full } : { moved: false, why: (res.stderr || res.stdout).trim() };
}

/** The path of the worktree with `full` (`refs/heads/...`) checked out, from `git worktree list --porcelain`; null if none. Throws when git never answered (askGit). */
export function worktreeHolding(git, full) {
  const res = askGit(git, ["worktree", "list", "--porcelain"]);
  if (res.code !== 0) return null;
  for (const block of res.stdout.split(/\n\s*\n/)) {
    const lines = block.split("\n");
    const path = lines.find((l) => l.startsWith("worktree "));
    if (path && lines.includes(`branch ${full}`)) return path.slice("worktree ".length);
  }
  return null;
}

/**
 * `--roster-guard` from the command line: 0 clean (or fixed); 1 drift, a
 * failed generator, or AI attribution on what main would gain (the merge's
 * own commits and the fixed one; a scan that cannot run counts as one),
 * when --fix moves nothing.
 */
function rosterGuardMain(opts, repo) {
  const git = makeGit(repo);
  const say = (line) => process.stderr.write(`[roster-guard] ${line}\n`);
  const base = opts.guardBase || `${opts.remote}/${opts.main}`;
  const tipRef = opts.guardTip || "HEAD";
  const tip = revParse(git, tipRef);
  if (!tip) {
    process.stderr.write(`pill-merge-train: --tip ${tipRef} is not a commit\n`);
    return 2;
  }
  if (!revParse(git, base)) {
    process.stderr.write(`pill-merge-train: --base ${base} is not a commit (fetch it, or name one)\n`);
    return 2;
  }
  const logDir = mkdtempSync(join(tmpdir(), "pill-roster-guard-"));
  const worktree = makeWorktree(git, logDir);
  let r;
  try {
    r = rosterGuard({ git, worktree, base, tip, log: say });
  } finally {
    worktree.dispose();
    rmSync(logDir, { recursive: true, force: true });
  }
  // What main would gain, the hand-made merge's own commits and the guard's
  // fixed commit too, holds no AI attribution (the train's push gate, for a
  // merge the train did not make): a hit is exit 1 and moves nothing. A scan
  // that cannot run fails closed.
  if (r.status !== "error") {
    const end = r.status === "drift" ? r.commit : tip;
    try {
      r.ai = aiAttribution(git, `${r.base}..${end}`);
    } catch (err) {
      r.ai = null;
      r.aiError = err.message;
    }
  }
  const aiHeld = !!r.aiError || r.ai?.length > 0;
  if (aiHeld) r.ok = false;
  if (r.status === "drift" && opts.guardFix) {
    r.fix = aiHeld ? { moved: false, why: "AI attribution on the commits main would gain" } : advanceRef(git, tipRef, tip, r.commit);
    if (r.fix.moved) r.ok = true;
  }
  if (opts.json) process.stdout.write(`${JSON.stringify(r)}\n`);
  else {
    const range = `${r.base.slice(0, 10)}..${tip.slice(0, 10)}`;
    const why = r.touched ? `${r.files.length} integration file(s) changed in ${range}` : `no integration change in ${range}`;
    if (r.status === "clean") process.stdout.write(`roster-guard: clean (${why}; roster.gen.ts and icons.gen.ts match the plugins)\n`);
    else if (r.status === "no-generator") process.stdout.write(`roster-guard: no ${ROSTER_GEN} at ${tip.slice(0, 10)}; nothing to check\n`);
    else if (r.status === "error") {
      process.stdout.write(`roster-guard: FAILED: ${r.error}\n`);
      if (r.commit !== tip) process.stdout.write(`roster-guard: ${r.generated.join(" and ")} behind the plugins, written again in ${r.commit}; its checks were not planned and nothing was moved: rerun\n`);
    } else {
      const what = `${r.generated.join(" and ")} behind the plugins${r.inherited ? " (inherited: main already carried it)" : ""}; ${why}`;
      if (r.fix?.moved) process.stdout.write(`roster-guard: fixed: ${what}; ${r.fix.ref} -> ${r.commit}\n`);
      else if (opts.guardFix) process.stdout.write(`roster-guard: DRIFT: ${what}; not moved (${r.fix?.why}); the fixed commit is ${r.commit}\n`);
      else process.stdout.write(`roster-guard: DRIFT: ${what}; rerun with --fix (or push ${r.commit}, ${tipRef} with them written again)\n`);
    }
    if (r.checks.length) {
      // On a drift they are the fixed commit's, not the tip's: a docs-only tip alone may plan none.
      process.stdout.write(`roster-guard: the train would run ${r.checks.length} check(s) on ${r.base.slice(0, 10)}..${r.commit.slice(0, 10)}; none is run here: have a green receipt for each before main-push:\n`);
      for (const c of r.checks) process.stdout.write(`  ${c.name}: (cd ${c.cwd} && ${c.cmd})\n`);
    }
    if (r.aiError) process.stdout.write(`roster-guard: FAILED: ${r.aiError}\n`);
    else if (r.ai?.length) {
      const end = r.status === "drift" ? r.commit : tip;
      process.stdout.write(`roster-guard: AI ATTRIBUTION: ${aiSummary(r.ai)} in ${r.base.slice(0, 10)}..${end.slice(0, 10)}; not for main until they are rewritten by a person's git identity (user.name and user.email, or GIT_AUTHOR_* and GIT_COMMITTER_*):\n`);
      for (const line of abortTailHead({ status: "ai-attribution", tail: r.ai.map((f) => `${f.commit} ${f.text}`).join("\n") })) process.stdout.write(`  ${line}\n`);
    }
  }
  return r.ok ? 0 : 1;
}

// ---------------------------------------------------------------------------
// Verification plan

/** The mobile shell's package: its static checks run on any change under it (planVerification). */
export const MOBILE_PKG = "pill/mobile";
/**
 * Its check that the phones and the desktop say one thing one way in Chinese: a change to the desktop's words alone
 * plans it, by itself (planVerification). `by`: the words the check reads, what macOS and the Windows installer say, and
 * the configs that put those in a build.
 */
export const NATIVE_I18N = Object.freeze({
  test: "scripts/native-i18n.test.mjs",
  by: /^pill\/desktop\/(?:chinese\/|macos\/[^/]+\.lproj\/|windows\/[^/]+Chinese\.nsh$|src\/(?:i18n|oauth_capture)\.rs$)/,
});
/** What holds the web app to the native bridge of the oldest mobile app it is offered to (planVerification). */
export const MOBILE_OTA_COMPAT = "pill/scripts/check-mobile-ota-compat.mjs";

/** The same web app run in an app older than it, over the bridge's registries. A step of its own, so not among its package's node tests (planVerification). */
export const MOBILE_OLD_APP = Object.freeze({
  pkg: "pill/client/app",
  test: "src/platform/otaCompat.test.mjs",
  // The bridge, what the test loads with it (client/sync's too), the registries, and the guard with all it reads them by.
  by: /^pill\/(?:client\/sync\/src\/(?:plainWay|tailnet|pill_link\/curve25519)\.ts$|client\/app\/(?:src\/(?:platform\/(?!.*\.test\.mjs$)|platform\/otaCompat\.test\.mjs$|files\/relayStream\.ts$|i18n\/[^/]+\.ts$|shell\/(?:mobileOta|workspace\.ts$))|test\/ts\.mjs$|tools\/(?:list-unit-tests|run-directly)\.mjs$)|mobile\/(?:bridge-contract|ota-compat|native-shells)\.json$|mobile\/scripts\/(?:swift|kotlin)-source\.mjs$|scripts\/check-mobile-ota-compat\.mjs$)/,
});

/** The external agents' skill: its one built file is committed, so what it is built from plans its check (touchesAgentSkill). */
export const AGENT_SKILL_PKG = "pill/agent-skill";

/**
 * A client package's test of every frame its scripts make (pill/client/app's: none may ask for the microphone or the
 * camera, and each file that makes one is listed in it). It scans all of src/, so a change to any script there that it
 * names or that says `iframe`, a new one too, plans it (planVerification). `scans` and `says` are what it reads.
 */
export const FRAME_TEST = Object.freeze({ test: "test/iframe-permissions.test.mjs", scans: /^src\/.+\.[cm]?[jt]sx?$/, says: /iframe/i });

/**
 * pill-link's vectors, which the client packages' tests (`test/*.test.mjs`, `test/*.test.ts`) hold their TypeScript to,
 * as the crypto crate's hold the Rust: a change to one plans the tests that name it (planVerification), found by
 * reading them, so no table can miss one. `skip`: the tests that start a real relay or hub (Rust builds) say so in
 * their names, as CI's "Sync client pill.link tests (no hub)" relies on too.
 */
export const CLIENT_VECTORS = Object.freeze({ files: /^pill\/(vendor\/pill-link\/web\/test\/vectors[^/]*\.json)$/, skip: "the real hub" });

/** V8's heap for a client's tsc and vite build: its 2 GiB default runs out on pill/client/app (exit 134). A caller's own NODE_OPTIONS win. */
export const CLIENT_HEAP = 'NODE_OPTIONS="--max-old-space-size=4096${NODE_OPTIONS:+ $NODE_OPTIONS}"';

/**
 * The checks a change to `files` needs, scoped to what it touched.
 * `fs` answers questions about the tree being verified:
 *   exists(path), readJson(path), listDir(path), readText(path)
 * Returns [{ name, cwd, cmd, keys, pkg?, forceCi? }] (cwd repository-relative).
 * `keys` name what a step covers, to tell whether two changes need the same
 * checks: `js:<pkg>` (pill/agent-skill's too), `mobile:pill/mobile`, `mobile-ota-compat`, `brand-icons`, `integrations`, `scripts:*`,
 * `e2e:pill-deploy`, `rust:<workspace>` (a whole workspace, since a crate is
 * checked against its dependencies). A JS step's install is the verifier's (prepareNodeModules);
 * `forceCi` asks for a fresh one. A crate is touched by any file inside it
 * but what is never compiled in (neverCompiledIn: docs, entitlements): its
 * assets, fixtures, templates, migrations and other compiled-in files plan
 * its clippy and tests as its `src/` does. A file other crates compile in
 * from outside their folder (COMPILED_IN_ELSEWHERE: `pill/harnesses/*.json`,
 * `pill/providers/prices.json`, pill-hub's `src/tools.rs` in pill-node...)
 * plans those crates too. Any `.rs` or `Cargo.toml` change, or a file in that
 * table, also plans the table's drift guard (COMPILED_IN_GUARD), so the
 * branch that adds an include from outside its crate is the one it stops.
 * A file outside pill/mobile that its static checks read (MOBILE_OUTSIDE_READS)
 * plans the checks that read it, not all of them; and a change to those checks,
 * or to a module from outside they load, plans that table's drift guard
 * (MOBILE_READS_GUARD).
 * A change to where the hub words its refusals of a handoff or a push plans
 * the test of how this train reads them (HUB_WORDS_GUARD).
 * A client script that says `iframe` plans its package's test of every frame
 * (FRAME_TEST), beside the tests that name the script.
 * A client package's tests are those in `test/` and those kept in `src/` that
 * no file in `test/` imports (unwrappedSrcTests): one that changed, and one
 * that names a changed source.
 * One of pill-link's vectors files (CLIENT_VECTORS) plans the client packages'
 * tests that name it, beside the crypto crate's.
 * A file another crate's tests read at run time (RUNTIME_READS: a
 * `CARGO_MANIFEST_DIR` join, as pill-hub's sidebar_page_smoke.rs reads the
 * app's route.ts) plans just the test target that reads it (`--test`,
 * `--bin`, or `--lib` filtered to the reading module), never that crate's
 * clippy or whole suite; and the guard, which keeps that table whole. Lane A
 * compiles no Rust: there such a file plans the guard alone, and the reading
 * targets run after it merges (green-main-watch).
 *
 * SEPARATE_WORKSPACES (pill/tear-hosts, pill-node, the desktop shell) build
 * on other workspaces' crates by path: a change to one of those crates
 * (lockedPathCrates, direct or transitive), or to a manifest they inherit
 * from, plans that workspace's `cargo check`, off lane A. When its own
 * package's clippy and tests are planned already, the check is planned only
 * for a member they leave out (workspaceMembers: pill-node's vm/guest and
 * vm/wire) that links, itself or through others, such a crate or any crate
 * of such a manifest's workspace: pill/Cargo.toml's (pill-proto), but not
 * the root Cargo.toml's, whose zeron-* crates only pill-node links.
 *
 * A crate its workspace excludes (EXCLUDED_CRATES: the vendored keepass) can't
 * be tested there: a change to it plans the crate that builds it by path and
 * holds our tests of it (pill-vault-sync).
 *
 * A workspace root that is a package too (pill-node's): a change to its own
 * Cargo.toml or Cargo.lock reaches every member, but plans only that
 * package's clippy and tests, so the workspace's `cargo check` is planned
 * beside them while a member is left out, on every lane: lane A plans that
 * clippy and those tests too.
 *
 * Lane C-leaf (`plan.lane`): a crate whose only changes are its test targets'
 * own sources runs just those targets, not its whole suite: `--test <name>`
 * for `<crate>/tests/<name>.rs` (as pill-hub's integrations_suggest.rs), and
 * `--test <group>` for a file of a grouped binary's, `<crate>/tests/<group>/`
 * with a `main.rs` in it (as pill-record's). Either, changed, added or
 * deleted, also runs the crate's `tests/test_inventory.rs` when it has one:
 * it alone tells that a group's `main.rs` lists every file beside it, and
 * that a file directly in `tests/` is one meant to be a binary of its own. Its
 * clippy (`--all-targets`) is unchanged, and any other change to it (its
 * `src/` above all, `tests/common/`, which every group builds, or a fixture)
 * runs the whole suite as on every lane.
 *
 * `plan.docOnly` (docOnlyRust): the changed `.rs` files whose change is
 * comments alone. A crate touched by nothing else gets clippy (whose doc
 * lints such a change can fail) and `cargo doc`, and none of its tests.
 */
export function planVerification(files, fs, plan = {}) {
  const steps = [];
  const add = (step) => {
    if (!steps.some((s) => s.name === step.name)) steps.push(step);
  };

  // JS packages under pill/client/*: build (tsc + vite) and node tests.
  const packages = new Map();
  for (const file of files) {
    const m = /^(pill\/client\/[^/]+)\/(.+)$/.exec(file);
    if (!m || !fs.exists(`${m[1]}/package.json`)) continue;
    if (!packages.has(m[1])) packages.set(m[1], []);
    packages.get(m[1]).push(m[2]);
  }
  for (const [pkg, rels] of packages) {
    const manifest = fs.readJson(`${pkg}/package.json`) || {};
    const scripts = manifest.scripts || {};
    const forceCi = rels.includes("package-lock.json") || rels.includes("package.json");
    // Sibling packages its build reaches into (tsconfig `paths`, `file:` deps) get their node_modules first.
    const prepPkgs = [...siblingPackages(pkg, fs), pkg];
    const js = { cwd: pkg, pkg, forceCi, prepPkgs, keys: [`js:${pkg}`] };
    const build = scripts.build ? `${CLIENT_HEAP} npm run build` : scripts.typecheck ? `${CLIENT_HEAP} npm run typecheck` : null;
    if (build) add({ name: `${pkg}: build`, cmd: build, ...js });
    const sources = rels.filter((r) => /^src\/.+\.(ts|tsx|js|mjs|jsx)$/.test(r)).map((r) => r.replace(/\.(ts|tsx|js|mjs|jsx)$/, ""));
    // Each test's text is read once, for the wrappers and for what it names: over a commit a read is a git process.
    const texts = new Map();
    const readText = (path) => {
      if (!texts.has(path)) texts.set(path, fs.readText(path));
      return texts.get(path);
    };
    const srcTests = sources.length > 0 ? unwrappedSrcTests(pkg, { ...fs, readText }) : [];
    const tests = new Set(rels.filter((r) => (/^test\/.+\.test\.mjs$/.test(r) && fs.exists(`${pkg}/${r}`)) || srcTests.includes(r)));
    if (sources.length > 0) {
      // First, being few: the limit below is not to drop them.
      for (const t of srcTests) {
        if (tests.size >= 24) break;
        const text = readText(`${pkg}/${t}`) || "";
        if (sources.some((s) => srcTestNames(t, s).some((n) => text.includes(`"${n}"`) || text.includes(`"${n}.`)))) tests.add(t);
      }
      for (const t of fs.listDir(`${pkg}/test`).filter((n) => n.endsWith(".test.mjs"))) {
        if (tests.size >= 24) break;
        const text = readText(`${pkg}/test/${t}`) || "";
        if (sources.some((s) => text.includes(`${s}"`) || text.includes(`${s}.`) || text.includes(`${s}'`))) tests.add(`test/${t}`);
      }
    }
    // Past the 24 above, which would drop it from a large batch. A deleted script says nothing: only its name plans it.
    const frameTest = fs.readText(`${pkg}/${FRAME_TEST.test}`);
    if (frameTest !== null && rels.some((r) => FRAME_TEST.scans.test(r) && (frameTest.includes(r) || FRAME_TEST.says.test(fs.readText(`${pkg}/${r}`) || "")))) {
      tests.add(FRAME_TEST.test);
    }
    if (tests.size > 0) {
      // Strict as `npm test` and green-main-watch: a CDP deviceScaleFactor other than the launch's throws (app test/browser.mjs).
      add({ name: `${pkg}: node tests (${tests.size})`, cmd: `PILL_DSF_STRICT=1 node --test --test-concurrency=1 --test-timeout=180000 ${[...tests].sort().map(sh).join(" ")}`, ...js });
    }
  }

  // pill-link's vectors: the client tests that read them, on every lane.
  const vectors = files.map((f) => CLIENT_VECTORS.files.exec(f)?.[1]).filter(Boolean);
  for (const name of vectors.length > 0 ? fs.listDir("pill/client") : []) {
    const pkg = `pill/client/${name}`;
    if (!fs.exists(`${pkg}/package.json`)) continue;
    const tests = fs.listDir(`${pkg}/test`).filter((n) => /\.test\.(?:mjs|ts)$/.test(n)).filter((n) => {
      const text = fs.readText(`${pkg}/test/${n}`) || "";
      return vectors.some((v) => text.includes(v));
    });
    if (tests.length === 0) continue;
    const forceCi = files.includes(`${pkg}/package.json`) || files.includes(`${pkg}/package-lock.json`);
    const js = { cwd: pkg, pkg, forceCi, prepPkgs: [...siblingPackages(pkg, fs), pkg], keys: [`js:${pkg}`] };
    // The TypeScript ones run as built (client/sync's, into dist/); client/app's compile what they load themselves.
    if (tests.some((n) => n.endsWith(".ts"))) add({ name: `${pkg}: build`, cmd: `${CLIENT_HEAP} npm run build`, ...js });
    const run = tests.map((n) => (n.endsWith(".ts") ? `dist/test/${n.slice(0, -3)}.js` : `test/${n}`));
    add({ name: `${pkg}: tests that read pill-link's vectors (${run.length})`, cmd: `node --test --test-concurrency=1 --test-timeout=180000 --test-skip-pattern=${sh(CLIENT_VECTORS.skip)} ${run.map(sh).join(" ")}`, ...js });
  }

  // pill/mobile: the shell's static checks (every scripts/*.test.mjs: the iOS Swift read as text, beside the installed
  // @capacitor/ios's own, the Android manifest, the web sync's config) and the push vectors against their generator,
  // on any change under it but Markdown no check reads (mobileTestReads: README.md's method table and keyboard note
  // are contract, #38530 N2). Its node_modules are the verifier's (`pkg`, a fresh `npm ci` when its manifest or
  // lockfile changed); no Xcode or Gradle. CI's scripts-static-lint runs the same.
  if (files.some((f) => f.startsWith(`${MOBILE_PKG}/`) && (!f.endsWith(".md") || mobileTestReads(f, fs))) && fs.exists(`${MOBILE_PKG}/package.json`)) {
    const scripts = (fs.readJson(`${MOBILE_PKG}/package.json`) || {}).scripts || {};
    const cmd = ["test", "test:vectors"].filter((s) => scripts[s]).map((s) => (s === "test" ? "npm test" : `npm run ${s}`)).join(" && ");
    const forceCi = files.includes(`${MOBILE_PKG}/package.json`) || files.includes(`${MOBILE_PKG}/package-lock.json`);
    if (cmd) add({ name: `${MOBILE_PKG}: static checks`, cwd: MOBILE_PKG, cmd, pkg: MOBILE_PKG, forceCi, prepPkgs: [MOBILE_PKG], keys: [`mobile:${MOBILE_PKG}`] });
  } else {
    if (files.some((f) => NATIVE_I18N.by.test(f)) && fs.exists(`${MOBILE_PKG}/${NATIVE_I18N.test}`)) {
      // The desktop's Chinese alone: the one check of pill/mobile's that reads all of it. It imports nothing installed.
      add({ name: `${MOBILE_PKG}: the desktop's Chinese as the phones say it`, cwd: MOBILE_PKG, cmd: `node --test ${sh(NATIVE_I18N.test)}`, keys: [`mobile:${MOBILE_PKG}`] });
    }
    // A file outside it that its checks read (MOBILE_OUTSIDE_READS): those checks alone, not the minutes all of them take.
    const readers = mobileReadersOf(files).filter((t) => fs.exists(`${MOBILE_PKG}/${t}`));
    if (readers.length > 0 && fs.exists(`${MOBILE_PKG}/package.json`)) {
      add({ name: `${MOBILE_PKG}: checks that read what changed (${readers.length})`, cwd: MOBILE_PKG, cmd: `node --test ${readers.map(sh).join(" ")}`, pkg: MOBILE_PKG, forceCi: false, prepPkgs: [MOBILE_PKG], keys: [`mobile:${MOBILE_PKG}`] });
    }
  }

  // The native bridge as both apps and the web app have it, and the web app in an app older than it: a change to the web
  // app's side alone, or to what reads it, breaks them too, and plans at most the checks of pill/mobile's that name it.
  const oldApp = fs.exists(`${MOBILE_OLD_APP.pkg}/${MOBILE_OLD_APP.test}`) && files.some((f) => MOBILE_OLD_APP.by.test(f));
  if (oldApp) {
    const { pkg, test } = MOBILE_OLD_APP;
    const forceCi = files.includes(`${pkg}/package.json`) || files.includes(`${pkg}/package-lock.json`);
    add({ name: "mobile web UI: in an app older than it", cwd: pkg, cmd: `node --test ${sh(test)}`, pkg, forceCi, prepPkgs: [...siblingPackages(pkg, fs), pkg], keys: [`js:${pkg}`] });
  }
  if (fs.exists(MOBILE_OTA_COMPAT) && files.some((f) => MOBILE_OLD_APP.by.test(f) || /^pill\/client\/(?:app|sync)\/src\/.+(?<!\.test)\.[cm]?[jt]sx?$/.test(f))) {
    add({ name: "mobile web UI: the bridge of the apps it is offered to", cwd: ".", cmd: `node ${sh(MOBILE_OTA_COMPAT)}`, keys: ["mobile-ota-compat"] });
  }

  // pill/agent-skill: `npm test` (typecheck, the committed pill-agent.mjs is what the sources build, its tests), as CI
  // runs it. It takes in client/sync's sources but none of its packages, so only its own node_modules are prepared.
  if (files.some(touchesAgentSkill) && (fs.readJson(`${AGENT_SKILL_PKG}/package.json`) || {}).scripts?.test) {
    const forceCi = files.includes(`${AGENT_SKILL_PKG}/package.json`) || files.includes(`${AGENT_SKILL_PKG}/package-lock.json`);
    add({ name: `${AGENT_SKILL_PKG}: check`, cwd: AGENT_SKILL_PKG, cmd: "npm test", pkg: AGENT_SKILL_PKG, forceCi, prepPkgs: [AGENT_SKILL_PKG], keys: [`js:${AGENT_SKILL_PKG}`] });
  }

  // The brand icon gate, whole, as CI and every release run it: an icon off its master is stopped here, not at a release.
  if (fs.exists(BRAND_ICONS) && touchesBrandIcons(files, fs)) add({ name: "brand icons: every icon and mark as its master", cwd: ".", cmd: `node ${sh(BRAND_ICONS)}`, keys: ["brand-icons"] });

  // Integrations: offline audit + roster agrees with the manifests.
  if (touchesIntegrations(files) || files.some((f) => GENERATED_PATHS.includes(f))) {
    if (fs.exists("pill/scripts/audit-integrations.mjs")) add({ name: "integrations: offline audit", cwd: ".", cmd: "node pill/scripts/audit-integrations.mjs --offline --require-icons", keys: ["integrations"] });
    if (fs.exists(ROSTER_GEN)) add({ name: "integrations: roster.gen.ts check", cwd: ".", cmd: `node ${ROSTER_GEN} --check`, keys: ["integrations"] });
  }

  // pill/scripts: its node tests (for what they import from elsewhere too), and the shell test of each touched script.
  const scriptFiles = files.filter((f) => f.startsWith("pill/scripts/"));
  if (scriptFiles.some((f) => f.endsWith(".mjs")) || files.some((f) => SCRIPT_TESTS_IMPORT.includes(f))) {
    const nodeTests = fs.listDir("pill/scripts/tests").filter((n) => n.endsWith(".test.mjs"));
    if (nodeTests.length > 0) add({ name: "pill/scripts: node tests", cwd: ".", cmd: `node --test ${nodeTests.map((n) => sh(`pill/scripts/tests/${n}`)).join(" ")}`, keys: ["scripts:node"] });
  }
  for (const f of scriptFiles) {
    const m = /^pill\/scripts\/(?:tests\/)?([^/.]+)(?:\.[a-z]+)?(?:\/.*)?$/.exec(f);
    if (!m) continue;
    const test = `pill/scripts/tests/${m[1]}.sh`;
    if (fs.exists(test)) add({ name: `pill/scripts: ${m[1]}.sh`, cwd: ".", cmd: `bash ${sh(test)}`, keys: [`scripts:${m[1]}`] });
  }

  // Beside a change to the build script or the test itself, planned above by its name.
  if (files.some((f) => WINDOWS_DESKTOP_SURFACE.some((s) => (s.endsWith("/") ? f.startsWith(s) : f === s))) && fs.exists(WINDOWS_DESKTOP_TEST)) {
    add({ name: "pill/scripts: build-windows-desktop.sh", cwd: ".", cmd: `bash ${sh(WINDOWS_DESKTOP_TEST)}`, keys: ["scripts:build-windows-desktop"] });
  }
  if (files.some((f) => SIGN_WINDOWS_SURFACE.some((s) => (s.endsWith("/") ? f.startsWith(s) : f === s))) && fs.exists(SIGN_WINDOWS_TEST)) {
    add({ name: "pill/scripts: sign-windows-release.sh", cwd: ".", cmd: `bash ${sh(SIGN_WINDOWS_TEST)}`, keys: ["scripts:sign-windows-release"] });
  }
  if (files.some((f) => SIGN_MACOS_SURFACE.includes(f)) && fs.exists(SIGN_MACOS_TEST)) {
    add({ name: "pill/scripts: sign-macos-tarballs.sh", cwd: ".", cmd: `bash ${sh(SIGN_MACOS_TEST)}`, keys: ["scripts:sign-macos-tarballs"] });
  }
  if (files.some((f) => ENTITLEMENTS_SURFACE.includes(f)) && fs.exists(ENTITLEMENTS_TEST)) {
    add({ name: "pill/scripts: check-macos-entitlements.sh", cwd: ".", cmd: `bash ${sh(ENTITLEMENTS_TEST)}`, keys: ["scripts:check-macos-entitlements"] });
  }
  // Likewise: a change that breaks the split, or the gate a ruleset requires, is stopped before main has it.
  if (files.some((f) => OFFLINE_SHARDS_SURFACE.includes(f)) && fs.exists(OFFLINE_SHARDS_TEST)) {
    add({ name: "pill/scripts: offline-tests.sh", cwd: ".", cmd: `bash ${sh(OFFLINE_SHARDS_TEST)}`, keys: ["scripts:offline-tests"] });
  }

  // COMPILED_IN_ELSEWHERE's drift guard, on its own: a Rust change can add an include (or #[path]) from
  // outside its crate that the table misses, and that branch, not the next scripts batch, must go red.
  // Already in "pill/scripts: node tests" when that runs.
  if (!steps.some((s) => s.keys.includes("scripts:node")) && fs.exists(COMPILED_IN_GUARD.test)) {
    if (files.some((f) => /\.rs$|(^|\/)Cargo\.toml$/.test(f) || compiledInBy(f).length > 0 || runtimeReadersOf(f).length > 0)) {
      add({ name: "pill/scripts: compiled-in drift guard", cwd: ".", cmd: `node --test --test-name-pattern=${sh(COMPILED_IN_GUARD.pattern)} ${sh(COMPILED_IN_GUARD.test)}`, keys: ["scripts:compiled-in"] });
    }
  }

  // MOBILE_OUTSIDE_READS' drift guard, likewise: the branch whose mobile check starts to read a file outside
  // pill/mobile is the one it stops. So is one that changes a module from outside it that such a check loads.
  if (!steps.some((s) => s.keys.includes("scripts:node")) && fs.exists(MOBILE_READS_GUARD.test) && files.some((f) => /^pill\/mobile\/(?:scripts|fdroid)\/[^/]+\.(?:mjs|sh)$/.test(f) || MOBILE_READS_GUARD.modules.includes(f))) {
    add({ name: "pill/scripts: mobile reads drift guard", cwd: ".", cmd: `node --test --test-name-pattern=${sh(MOBILE_READS_GUARD.pattern)} ${sh(MOBILE_READS_GUARD.test)}`, keys: ["scripts:mobile-reads"] });
  }

  // The hub's words for a refusal, likewise: the branch that rewords one is the one it stops.
  if (!steps.some((s) => s.keys.includes("scripts:node")) && fs.exists(HUB_WORDS_GUARD.test) && files.some((f) => HUB_WORDS_GUARD.files.includes(f))) {
    add({ name: "pill/scripts: the hub's refusals as the merge train reads them", cwd: ".", cmd: `node --test --test-name-pattern=${sh(HUB_WORDS_GUARD.pattern)} ${sh(HUB_WORDS_GUARD.test)}`, keys: ["scripts:hub-words"] });
  }

  // pill-deploy's own suite: the macOS signing/TCC guards (ad hoc refusal,
  // Developer ID pick, entitlements, post-swap WARN) and the hub/web deploy
  // on stand-in hosts. The train gates it before main moves; CI's e2e step
  // runs it after.
  if (files.some((f) => PILL_DEPLOY_SURFACE.includes(f)) && fs.exists(PILL_DEPLOY_TEST)) {
    add({ name: "pill/e2e: pill-deploy.test.mjs", cwd: ".", cmd: `PILL_DEPLOY_TEST_STRICT=1 node --test --test-concurrency=1 --test-timeout=300000 ${sh(PILL_DEPLOY_TEST)}`, keys: ["e2e:pill-deploy"] });
  }

  // The prebuilt Office WASM (committed, synced on Boat): a change to what it
  // is built from (crates/office{,-wasm}, the workspace manifest or lock, the
  // toolchain pin) or to the prebuilt files is checked against its
  // SHA256SUMS and SOURCES fingerprint, with no build; a change to the check
  // itself runs its test too.
  if (touchesOfficeWasm(files) && fs.exists(OFFICE_WASM_SOURCES)) {
    add({ name: "office: prebuilt client wasm synced", cwd: "pill", cmd: `bash ${sh(OFFICE_WASM_SOURCES.replace(/^pill\//, ""))} --check`, keys: ["office:wasm-sources"] });
    if (files.includes(OFFICE_WASM_SOURCES) && fs.exists(OFFICE_WASM_SOURCES_TEST)) {
      add({ name: "pill/scripts: client-wasm-sources.sh", cwd: ".", cmd: `bash ${sh(OFFICE_WASM_SOURCES_TEST)}`, keys: ["scripts:client-wasm-sources"] });
    }
  }
  // The prebuilt PDF WASM, the same way (crates/pdf-wasm, a workspace of its
  // own, and the toolchain pin).
  if (touchesPdfWasm(files) && fs.exists(PDF_WASM_SOURCES)) {
    add({ name: "pdf: prebuilt client wasm synced", cwd: "pill", cmd: `bash ${sh(PDF_WASM_SOURCES.replace(/^pill\//, ""))} --check`, keys: ["pdf:wasm-sources"] });
    if (files.includes(PDF_WASM_SOURCES) && fs.exists(PDF_WASM_SOURCES_TEST)) {
      add({ name: "pill/scripts: pdf-wasm-sources.sh", cwd: ".", cmd: `bash ${sh(PDF_WASM_SOURCES_TEST)}`, keys: ["scripts:pdf-wasm-sources"] });
    }
  }
  // Beside it, the crate's fonts and licences against their publishers' sha256s: the check above only says the copies
  // are the crate's.
  if (touchesPdfWasm(files) && fs.exists(PDF_FONT_PINS)) {
    add({ name: "pdf: fonts are their publishers'", cwd: ".", cmd: `python3 -I ${sh(PDF_FONT_PINS)} --check`, keys: ["pdf:font-pins"] });
  }
  // The app's companion font, against what its script builds: an edit of the script without a fresh font stops here.
  if (touchesCompanionFont(files) && fs.exists(COMPANION_FONT)) {
    add({ name: "client: the companion font is what its script builds", cwd: ".", cmd: `bash ${sh(COMPANION_FONT)}`, keys: ["client:companion-font"] });
  }
  // The client's bundled licence texts and notices, against what they are copies of.
  if (touchesClientLicenses(files) && fs.exists(CLIENT_LICENSES)) {
    add({ name: "client: bundled licences match their sources", cwd: ".", cmd: `node ${sh(CLIENT_LICENSES)} --check`, keys: ["client:licenses"] });
  }

  // Rust: clippy + tests for only the crates touched, grouped by workspace.
  const workspaces = new Map();
  const wholeWorkspaces = new Set();
  // Workspaces whose root is a package too (crateOf finds it) and whose own Cargo.toml or Cargo.lock changed.
  const ownWorkspaceFiles = new Set();
  // crate name -> its changed files, to tell a test-target-only change (C-leaf scoping).
  const crateFiles = new Map();
  // The crate a folder's changes plan (crateOf, by folder; for one in EXCLUDED_CRATES, the crate that tests it): a
  // batch's many files in one folder walk up once.
  const crateByDir = new Map();
  const crateOfCached = (file) => {
    const dir = dirname(file);
    if (!crateByDir.has(dir)) {
      const testedBy = EXCLUDED_CRATES.find(([excluded]) => `${dir}/`.startsWith(`${excluded}/`))?.[1];
      crateByDir.set(dir, crateOf(testedBy ? `${testedBy}/Cargo.toml` : file, fs));
    }
    return crateByDir.get(dir);
  };
  // The crate in a folder COMPILED_IN_ELSEWHERE names, once each.
  const crateAt = new Map();
  // Test targets that read a changed file at run time (RUNTIME_READS), by crate name:
  // { crate, tests: Set, bins: Set, lib: Set of module filters ("" for the whole lib) }.
  const reads = new Map();
  // Files whose change is comments alone (docOnlyRust, `plan.docOnly`), and the crates something more changed in: a
  // crate with none of that is documented, not tested.
  const docOnly = new Set(plan.docOnly || []);
  const codeTouched = new Set();
  const touch = (crate, file, docs = false) => {
    if (!docs) codeTouched.add(crate.name);
    if (!workspaces.has(crate.workspace)) workspaces.set(crate.workspace, new Set());
    workspaces.get(crate.workspace).add(crate.name);
    if (!crateFiles.has(crate.name)) crateFiles.set(crate.name, []);
    if (!crateFiles.get(crate.name).includes(file)) crateFiles.get(crate.name).push(file);
  };
  for (const file of files) {
    // A toolchain or cargo config change reaches every workspace under it.
    if (/(^|\/)(rust-toolchain(\.toml)?|\.cargo\/config(\.toml)?)$/.test(file)) {
      const root = file.includes(".cargo/") ? file.replace(/(^|\/)\.cargo\/config(\.toml)?$/, "") : file.replace(/(^|\/)?rust-toolchain(\.toml)?$/, "");
      for (const ws of workspacesUnder(root || ".", fs)) wholeWorkspaces.add(ws);
      continue;
    }
    // Files other crates compile in (COMPILED_IN_ELSEWHERE: pill/harnesses/*.json, pill/providers/prices.json,
    // another crate's src/ by include_str! or #[path]...): those crates too, Markdown included.
    for (const dir of compiledInBy(file)) {
      if (!crateAt.has(dir)) crateAt.set(dir, crateOf(`${dir}/Cargo.toml`, fs));
      if (crateAt.get(dir)) touch(crateAt.get(dir), file);
    }
    // Files other crates' tests read at run time (RUNTIME_READS): just the test target that reads it, off lane A,
    // which compiles no Rust (green-main-watch runs those targets after it merges; the guard still runs here).
    for (const src of plan.lane === "A" ? [] : runtimeReadersOf(file, plan.runtimeReads)) {
      if (!fs.exists(src)) continue; // a reader gone from the tree reads nothing
      const target = runtimeReadTarget(src, fs);
      if (!target) {
        // No target of its own (build.rs, a shared tests/common/ module): its crate's whole suite.
        const crate = crateOf(src, fs);
        if (crate) touch(crate, src);
        continue;
      }
      const { crate } = target;
      if (!reads.has(crate.name)) reads.set(crate.name, { crate, tests: new Set(), bins: new Set(), lib: new Set() });
      const r = reads.get(crate.name);
      if (target.test) r.tests.add(target.test);
      else if (target.bin) r.bins.add(target.bin);
      else r.lib.add(target.lib);
    }
    if (!plansOwnCrate(file)) continue;
    const crate = crateOfCached(file);
    if (crate) {
      touch(crate, file, docOnly.has(file));
      const root = file === crate.workspace || file === crate.workspace.replace(/Cargo\.toml$/, "Cargo.lock");
      if (root && /^\[workspace\]/m.test(fs.readText(crate.workspace) || "")) ownWorkspaceFiles.add(crate.workspace);
    } else if (/(^|\/)Cargo\.(lock|toml)$/.test(file)) {
      const ws = file.replace(/Cargo\.(lock|toml)$/, "Cargo.toml");
      if (fs.exists(ws)) wholeWorkspaces.add(ws);
    }
  }
  // A workspace root's own manifest or lock reaches every member (pill-node's: vm/guest and vm/wire), but its package's
  // `-p` steps compile no other member's bins or tests: check the whole workspace, unless every member is planned
  // (always so in a workspace of one package: the desktop shell, tear-hosts).
  for (const ws of ownWorkspaceFiles) {
    if (workspaceMembers(ws, fs).some((name) => !workspaces.get(ws)?.has(name))) wholeWorkspaces.add(ws);
  }
  // SEPARATE_WORKSPACES build on crates from outside their workspace: a change to one they link, or to a manifest
  // those crates inherit versions from (the workspace's own --locked lock can go stale), checks them too. With the
  // workspace's own package planned, its clippy checks as much for that package, but `-p pill-node` compiles no other
  // member's bins or tests: the check stays while a member not planned (vm/guest, vm/wire) links, itself or through
  // others, a touched crate or a crate of a changed manifest's workspace. Those members inherit nothing themselves:
  // pill/Cargo.toml reaches them through pill-proto, and the root Cargo.toml does not, as only pill-node links a crate
  // of its workspace, so beside pill-node's own steps it plans no second compile (103 to 191 s). With only another
  // member planned, the package itself is not compiled, so the check goes by the whole lock and any inherited
  // manifest. Lane A compiles no Rust for them: CI checks tear-hosts and pill-node after the merge.
  if (plan.lane !== "A") {
    const touched = new Set([...workspaces.values()].flatMap((names) => [...names]));
    for (const { manifest, inherits } of SEPARATE_WORKSPACES) {
      if (!fs.exists(manifest)) continue;
      const planned = workspaces.get(manifest);
      const own = packageName(fs.readText(manifest) || "");
      const changed = inherits.filter((f) => files.includes(f));
      let reached;
      if (own && !planned?.has(own)) {
        reached = changed.length > 0 || (touched.size > 0 && lockedPathCrates(manifest, fs).some((name) => touched.has(name)));
      } else {
        const unplanned = workspaceMembers(manifest, fs).filter((name) => !planned?.has(name));
        const reach = new Set(lockedReach(manifest, unplanned, fs));
        // With no lock to tell by, a changed manifest counts as reaching them: the check's --locked then says it is missing.
        const unlocked = !fs.exists(manifest.replace(/Cargo\.toml$/, "Cargo.lock"));
        // Its lock names its crates in one read; workspaceMembers lists every folder under it, a git call each in gitTreeFs.
        // A lock also names the path crates its workspace links from another (the root's: pill-proto, through zeron-engine),
        // which inherit from that one's manifest: those another of `inherits` lists as members are not this one's.
        const cratesOf = (inh) => {
          if (!fs.exists(inh.replace(/Cargo\.toml$/, "Cargo.lock"))) return workspaceMembers(inh, fs);
          const others = new Set(inherits.filter((f) => f !== inh).flatMap((f) => listedMembers(f, fs)));
          return lockedPathCrates(inh, fs).filter((name) => !others.has(name));
        };
        const inherited = () => changed.some((inh) => unlocked || cratesOf(inh).some((name) => reach.has(name)));
        reached = unplanned.length > 0 && ([...touched].some((name) => reach.has(name)) || inherited());
      }
      if (reached) wholeWorkspaces.add(manifest);
    }
  }
  const env = fs.exists("pill/scripts/boat-rust-env.sh") ? ". pill/scripts/boat-rust-env.sh && " : "";
  // The desktop shell's build.rs (tauri-build) wants its git-ignored sidecars
  // and resources present: placeholders in the verify worktree, never committed.
  // The stack scan commits no lock for --locked to hold it to: it takes Pill's, as its run.sh does.
  const wsPrep = (ws) => {
    if (ws === DESKTOP_WORKSPACE && fs.exists(DESKTOP_PLACEHOLDERS)) return `bash ${DESKTOP_PLACEHOLDERS} && `;
    if (ws === STACK_SCAN_WORKSPACE) return `cp pill/Cargo.lock ${dirname(ws)}/Cargo.lock && (cd ${dirname(ws)} && cargo metadata --format-version 1 >/dev/null) && `;
    return "";
  };
  // Cargo runs from the workspace's own folder, never from the root with --manifest-path: cargo finds
  // .cargo/config.toml upward from where it runs, so only there does pill/.cargo/config.toml apply
  // (LIBSQLITE3_FLAGS, Linux scripts/fast-link), as in CI. The env and the prep above still run from the root.
  const wsDir = (ws) => (ws.includes("/") ? ws.slice(0, ws.lastIndexOf("/")) : ".");
  const inWs = (ws) => (wsDir(ws) === "." ? "" : `cd ${sh(wsDir(ws))} && `);
  for (const ws of wholeWorkspaces) {
    add({ name: `rust: cargo check ${ws}`, cwd: ".", cmd: `${env}${wsPrep(ws)}${inWs(ws)}cargo check --locked --workspace --all-targets`, keys: [`rust:${ws}`] });
  }
  // The test targets a crate's changed files are the sources of (C-leaf), sorted; null: its whole suite.
  const testTargets = (name) => {
    if (plan.lane !== "C-leaf") return null;
    const targets = new Set();
    for (const file of crateFiles.get(name) || []) {
      const dir = crateDirOf(file, fs);
      if (!dir || packageName(fs.readText(`${dir}/Cargo.toml`) || "") !== name) return null;
      const m = /^tests\/(?:([A-Za-z0-9_-]+)\/.+|[A-Za-z0-9_-]+)\.rs$/.exec(file.slice(dir.length + 1));
      if (!m || m[1] === "common") return null; // tests/common/ is built into every group
      const folder = m[1] && `${dir}/tests/${m[1]}`;
      const entry = folder ? `${folder}/main.rs` : file;
      if (fs.exists(entry)) {
        const target = runtimeReadTarget(entry, fs);
        if (!target?.test) return null;
        targets.add(target.test);
      } else if (folder && fs.exists(folder)) {
        return null; // a folder with no main.rs: a helper of who knows which targets, or a group that lost its own
      } // else a deleted target, or a group deleted whole: nothing of it to run
      const inventory = `${dir}/tests/test_inventory.rs`;
      if (fs.exists(inventory)) {
        const target = runtimeReadTarget(inventory, fs);
        if (!target?.test) return null;
        targets.add(target.test);
      }
    }
    return [...targets].sort();
  };
  const nextest = (args, test = args) =>
    `if cargo nextest --version >/dev/null 2>&1; then cargo nextest run --locked ${args} --no-tests=pass; else cargo test --locked ${test}; fi`;
  // Crates whose whole suite runs, and the test targets a scoped (C-leaf) crate runs: a runtime read adds no more.
  const wholeCrates = new Set();
  const scopedTargets = new Map();
  for (const [ws, names] of workspaces) {
    const sorted = [...names].sort();
    const pkgs = sorted.map((n) => `-p ${sh(n)}`).join(" ");
    add({ name: `rust: clippy ${sorted.join(",")}`, cwd: ".", cmd: `${env}${wsPrep(ws)}${inWs(ws)}cargo clippy --locked ${pkgs} --all-targets -- -D warnings`, keys: [`rust:${ws}`] });
    const whole = [];
    const scoped = [];
    // Comments alone: its tests (most of a batch's compile) are left out. Few can turn on a comment, but those that read
    // their crate's own source as text can (pill-hub's board.rs, keys.rs and local_key.rs): green-main-watch runs them
    // once it is on main. Clippy above stays, as its doc lints are the ones such a change can fail. Broken links stay
    // warnings: main has dozens (Jan 2027), so denying them would stop every such batch as base-red.
    const docs = sorted.filter((n) => !codeTouched.has(n));
    if (docs.length > 0) {
      add({ name: `rust: docs ${docs.join(",")}`, cwd: ".", keys: [`rust:${ws}`], cmd: `${env}${wsPrep(ws)}${inWs(ws)}cargo doc --no-deps --locked ${docs.map((n) => `-p ${sh(n)}`).join(" ")}` });
    }
    for (const n of sorted) {
      if (docs.includes(n)) continue;
      const targets = testTargets(n);
      if (targets) scoped.push([n, targets]);
      else whole.push(n);
    }
    for (const n of whole) wholeCrates.add(n);
    for (const [n, targets] of scoped) scopedTargets.set(n, targets);
    if (whole.length > 0) {
      const wholePkgs = whole.map((n) => `-p ${sh(n)}`).join(" ");
      add({ name: `rust: tests ${whole.join(",")}`, cwd: ".", keys: [`rust:${ws}`], cmd: `${env}${wsPrep(ws)}${inWs(ws)}${nextest(wholePkgs)}` });
    }
    for (const [n, targets] of scoped) {
      if (targets.length === 0) continue;
      const args = `-p ${sh(n)} ${targets.map((t) => `--test ${sh(t)}`).join(" ")}`;
      add({ name: `rust: tests ${n} (${targets.map((t) => `--test ${t}`).join(" ")})`, cwd: ".", keys: [`rust:${ws}`], cmd: `${env}${wsPrep(ws)}${inWs(ws)}${nextest(args)}` });
    }
  }
  // Runtime reads (RUNTIME_READS): the reading targets alone, no clippy (the file read is no Rust). Test and bin
  // targets in one step; the lib's tests in another, filtered to the reading modules (nextest's and libtest's
  // filters match a test's path by substring), the whole lib when lib.rs itself reads.
  for (const name of [...reads.keys()].sort()) {
    if (wholeCrates.has(name)) continue;
    const { crate, tests, bins, lib } = reads.get(name);
    const ws = crate.workspace;
    const pre = `${env}${wsPrep(ws)}${inWs(ws)}`;
    const already = scopedTargets.get(name) || [];
    const targets = [...[...tests].filter((t) => !already.includes(t)).sort().map((t) => ["--test", t]), ...[...bins].sort().map((b) => ["--bin", b])];
    if (targets.length > 0) {
      const args = `-p ${sh(name)} ${targets.map(([flag, t]) => `${flag} ${sh(t)}`).join(" ")}`;
      add({ name: `rust: reads ${name} (${targets.map((t) => t.join(" ")).join(" ")})`, cwd: ".", keys: [`rust:${ws}`], cmd: `${pre}${nextest(args)}` });
    }
    if (lib.size > 0) {
      const filters = lib.has("") ? [] : [...lib].sort();
      const words = filters.map((f) => ` ${sh(f)}`).join("");
      const args = `-p ${sh(name)} --lib`;
      add({ name: `rust: reads ${name} (--lib${filters.map((f) => ` ${f}`).join("")})`, cwd: ".", keys: [`rust:${ws}`], cmd: `${pre}${nextest(`${args}${words}`, `${args}${words ? ` --${words}` : ""}`)}` });
    }
  }
  return steps;
}

/** The crates of the programs Pill ships for Windows: their build scripts share pill/crates/win_versioninfo.rs. */
const WINDOWS_PROGRAM_CRATES = Object.freeze([
  "pill/crates/dictation-worker", "pill/crates/gateway", "pill/crates/hub", "pill/crates/node", "pill/crates/node/vm/krun", "pill/crates/plugin",
  "pill/crates/sandbox-blaxel", "pill/crates/sandbox-boat", "pill/crates/sandbox-boxd",
  "pill/crates/sandbox-daytona", "pill/crates/sandbox-e2b", "pill/crates/sandbox-instabox",
  "pill/crates/sandbox-modal", "pill/crates/sandbox-morph", "pill/crates/sandbox-sprites", "pill/crates/shim",
  "pill/crates/watchdog",
]);

/**
 * Files a crate compiles in from outside its own folder (include_str!,
 * include_bytes!, include!, `#[path]` modules, its build.rs: the aws manifest
 * among them, which pill-node's `src/integrations.rs` and
 * `src/integration_egress/tests.rs` include_str!), plus a few named files its
 * tests read at run time that plan the whole crate (harness-pins.json in
 * zeron-harness, the pill-link vectors, the wacli manifest, muse's
 * normalize.rs, the harness fixtures): those beside the crates
 * (`pill/Cargo.toml` is a virtual workspace, so crateOf finds no crate for
 * `pill/harnesses/*.json`) and those in another crate (pill-node compiles in
 * pill-hub's `src/tools.rs`). Other run-time reads (`CARGO_MANIFEST_DIR`
 * joins in tests) are RUNTIME_READS', which plan just the reading target.
 * `[path, crate folders]`: a path ending in `/` is a folder, all of it.
 * compiledInBy reads it; its drift guard (COMPILED_IN_GUARD) scans the tree's
 * include macros and `#[path]`s (and, through a `#[path]` or include! target,
 * what it includes in turn, for the crate including it), and fails on one
 * outside its crate missing here.
 */
export const COMPILED_IN_ELSEWHERE = Object.freeze([
  // Beside the crates.
  ["pill/harnesses/", ["pill/crates/hub", "pill/crates/node", "pill/crates/record"]],
  // zeron-harness's codex fault matrix test compiles in this one harness, not the folder.
  ["pill/harnesses/codex.json", ["crates/harness"]],
  ["pill/providers/", ["pill/crates/hub", "pill/crates/proto", "pill/crates/record"]],
  ["pill/forges/", ["pill/crates/hub"]],
  ["pill/packaging/harness-pins.json", ["pill/crates/hub", "pill/crates/node", "crates/harness"]],
  // pill-node's harness_install compiles in each guest lockfile.
  ["pill/packaging/guest-locks/", ["pill/crates/node"]],
  // pill-node's responsible & parent_death tests compile in PillNode.app's Info.plist.
  ["pill/packaging/macos-node/Info.plist", ["pill/crates/node"]],
  // Not the built-in integrations as a whole (pill-hub's build.rs carries every manifest in): their
  // offline audit checks them, and a manifest-only change stays lane C-leaf's (no whole pill-hub suite: a
  // pill-hub test that needs one reads it at run time, in RUNTIME_READS).
  ["pill/plugins/template-channel/", ["pill/crates/hub", "pill/crates/plugin"]],
  ["pill/plugins/sendblue/pill-plugin.json", ["pill/crates/plugin"]],
  ["pill/plugins/integrations/agent-browser/pill-plugin.json", ["pill/crates/node"]],
  ["pill/plugins/integrations/aws/pill-plugin.json", ["pill/crates/node"]],
  ["pill/plugins/integrations/jupyter/pill-plugin.json", ["pill/crates/node"]],
  ["pill/plugins/integrations/telegram/pill-plugin.json", ["pill/crates/node"]],
  ["pill/plugins/integrations/wacli/pill-plugin.json", ["pill/crates/node"]],
  ["pill/docs/plugins/", ["pill/crates/plugin"]],
  ["pill/client/sync/frames/", ["pill/crates/proto"]],
  // pill-proto's deliverable tests compile in this one fixture, not the folder (#71533).
  ["pill/client/app/test/fixtures/delivered-kinds.json", ["pill/crates/proto"]],
  // pill-hub's in_app tests read this one fixture, not the folder (#47266).
  ["pill/client/app/test/fixtures/in-app-blank.json", ["pill/crates/hub"]],
  ["pill/client/app/test/fixtures/telegram-before-in-app-login.json", ["pill/crates/hub"]],
  // pill-hub's sidebar_page_lint tests compile in this one fixture, not the folder (#40235).
  ["pill/client/app/test/fixtures/sidebar-pages-lint.json", ["pill/crates/hub"]],
  // They lint this one demo View too, not the folder.
  ["pill/client/app/demo/views/pull-requests/index.html", ["pill/crates/hub"]],
  // The page a sign-in comes back to: pill-proto's tests hold its look, pill-hub's the hashes its policy pins.
  ["pill/client/app/public/oauth/callback.html", ["pill/crates/hub", "pill/crates/proto"]],
  // The desktop's hidden drawing view holds its words for a failure to the client's own.
  ["pill/client/app/src/platform/native.ts", ["pill/desktop"]],
  // Its test on the real WebKit starts a view with the page's own first drawing.
  ["pill/client/app/src/deliverables/library/nativeStage.ts", ["pill/desktop"]],
  ["pill/mobile/test-vectors/", ["pill/crates/hub"]],
  ["pill/changelog/", ["pill/crates/release"]],
  ["pill/scripts/install.sh", ["pill/crates/release"]],
  ["pill/scripts/install.ps1", ["pill/crates/release"]],
  // Every program shipped for Windows carries its version (win_versioninfo.rs), by its crate's build.rs.
  ["pill/crates/build_version.rs", WINDOWS_PROGRAM_CRATES],
  ["pill/crates/win_versioninfo.rs", WINDOWS_PROGRAM_CRATES],
  ["pill/desktop/tauri.windows.conf.json", ["pill/crates/shim"]],
  ["pill/vendor/pill-link/web/test/vectors.json", ["pill/vendor/pill-link/crates/crypto"]],
  ["pill/vendor/pill-link/web/test/vectors-v2.json", ["pill/vendor/pill-link/crates/crypto"]],
  ["pill/vendor/pill-link/web/test/vectors-v3.json", ["pill/vendor/pill-link/crates/crypto"]],
  // In another crate.
  ["crates/proto/src/agent.rs", ["pill/crates/hub"]],
  ["crates/harness/src/acp/mod.rs", ["pill/crates/hub"]],
  ["crates/harness/src/muse/normalize.rs", ["pill/crates/node"]],
  ["crates/harness/src/pi/mod.rs", ["pill/crates/hub"]],
  ["crates/harness/src/watchdog.rs", ["pill/crates/hub"]],
  ["crates/harness/tests/fixtures/", ["crates/engine", "crates/voice-media"]],
  // zeron-harness checks a PDF with pill-files' own inspector (#[path], MM-2).
  ["pill/crates/files/src/pdf_facts.rs", ["crates/harness"]],
  // tear-hosts' handoff replies pin the hub's ask source as text (#38183).
  ["pill/crates/hub/src/asks.rs", ["pill/tear-hosts"]],
  ["pill/crates/hub/src/config.rs", ["pill/crates/watchdog"]],
  // The desktop shell's page server holds its content types to the hub's.
  ["pill/crates/hub/src/front.rs", ["pill/crates/watchdog", "pill/desktop"]],
  // pill-tui's tests hold what it asks a hub, and what it reads back, to the hub's own words.
  ["pill/crates/hub/src/places.rs", ["pill/crates/tui"]],
  ["pill/crates/hub/src/release.rs", ["pill/crates/release"]],
  ["pill/crates/hub/src/socket.rs", ["pill/crates/tui"]],
  ["pill/crates/hub/src/tools.rs", ["pill/crates/node"]],
  ["pill/crates/hub/tests/common/ports.rs", ["pill/crates/node"]],
  ["pill/crates/node/src/cua/discover.rs", ["pill/crates/watchdog"]],
  ["pill/crates/node/src/vm/exec.rs", ["pill/crates/hub"]],
  ["pill/crates/node/tests/fixtures/usage_frame.json", ["pill/crates/hub"]],
  // What a Stripe Link spend may be, one table for the three that check it.
  ["pill/crates/proto/fixtures/link-spend-amounts.json", ["pill/crates/hub", "pill/crates/record"]],
  // A thread's title from its first words: one table of cases, held by the hub's test and the client's.
  ["pill/crates/proto/fixtures/thread_titles.json", ["pill/crates/record"]],
  ["pill/crates/proto/src/card_payloads_kept.txt", ["pill/crates/hub"]],
  // How keys are found in a job's text: pill-record's upkeep test holds its rules' version to these sources.
  ["pill/crates/proto/src/link_tokens.rs", ["pill/crates/record"]],
  ["pill/crates/proto/src/userinfo.rs", ["pill/crates/record"]],
  ["pill/crates/proto/src/wire.rs", ["pill/crates/release"]],
  ["pill/crates/record/tests/common/", ["pill/crates/hub"]],
  // pill-hub's local_key tests look in this one for each call they expect tried, not the folder.
  ["pill/crates/record/tests/local_key.rs", ["pill/crates/hub"]],
  // pill-proto's oauth_page test holds the desktop shell's copy of the page to its own.
  ["pill/desktop/src/oauth_capture.rs", ["pill/crates/proto"]],
  // The stack scan compiles in the crypto crate's channel (#[path]), to reach what it keeps to itself.
  ["pill/vendor/pill-link/crates/crypto/src/channel.rs", ["pill/scripts/pill-link-stack-scan"]],
]);

/**
 * Crates their workspace leaves out (`exclude`) that are no workspace of their
 * own: another project's, vendored, which `cargo nextest run -p` refuses there
 * ("requires dev-dependencies and is not a member of the workspace"). A change
 * to one plans the clippy and tests of the crate that builds it by path and
 * holds our tests of it instead. `[crate folder, that crate's folder]`; a test
 * holds this to the tree's `exclude`s.
 */
export const EXCLUDED_CRATES = Object.freeze([
  // KeePassXC databases: keepassxc.rs's tests (history_versions_*) cover our fix to it.
  ["pill/vendor/keepass", "pill/crates/vault-sync"],
]);

/** The merge train's test of COMPILED_IN_ELSEWHERE against the tree, and the name pattern that runs it alone. */
export const COMPILED_IN_GUARD = Object.freeze({ test: "pill/scripts/tests/pill-merge-train.test.mjs", pattern: "compiled-in drift guard" });

/** The crate folders that compile in `file` from outside their own folder (COMPILED_IN_ELSEWHERE), sorted. */
export function compiledInBy(file) {
  const dirs = new Set();
  for (const [path, crates] of COMPILED_IN_ELSEWHERE) {
    if (path.endsWith("/") ? file.startsWith(path) : file === path) for (const dir of crates) dirs.add(dir);
  }
  return [...dirs].sort();
}

/**
 * Files a crate's tests read at run time from outside its own folder, through
 * a `CARGO_MANIFEST_DIR` join (`Path::new(env!("CARGO_MANIFEST_DIR"))
 * .join("../../client/app/src/route.ts")`, or one through a helper in the
 * same file: `fn pill_dir() -> PathBuf`, `const PILL_DIR: &str =
 * concat!(...)`, or a test's through such a `fn` in its crate's
 * tests/common/mod.rs), and that COMPILED_IN_ELSEWHERE does not already plan whole.
 * `[path, reader sources]`: a path ending in `/` is a folder, all of it. A
 * change to one plans just the targets its readers' tests run in
 * (runtimeReadTarget): `tests/<name>.rs`, or a file of `tests/<name>/main.rs`'s
 * binary, as `--test <name>`, `src/bin/<name>.rs` as `--bin <name>`, and any
 * other `src/` file as the lib's tests filtered to its module
 * (`--lib sidebar_page_smoke::`); never the crate's clippy or its whole suite, so a client or manifest change compiles one test target, not
 * pill-hub's every one. Lane A plans none of them (it compiles no Rust): its
 * merges leave them to green-main-watch, after main moves, and run just the
 * guard. The compiled-in drift guard (COMPILED_IN_GUARD) scans
 * the tree's joins and fails on one outside its crate missing here, in
 * COMPILED_IN_ELSEWHERE or in RUNTIME_READS_LEFT_TO_CI. A crate nested in the
 * reader's folder is outside it, and so is a folder that holds one.
 */
export const RUNTIME_READS = Object.freeze([
  // pill-node runs its bare Pi jobs on the harness's fake one.
  ["crates/harness/tests/fixtures/fake-pi-standby.py", ["pill/crates/node/tests/pi_bare_jobs.rs"]],
  // pill-hub's local_key test holds its section on the local socket to what the hub holds.
  ["SECURITY.md", ["pill/crates/hub/src/local_key.rs"]],
  [".github/workflows/ci.yml", ["crates/harness/tests/harness_contracts.rs"]],
  [".github/workflows/harness-smoke.yml", ["crates/harness/tests/harness_contracts.rs"]],
  [".github/workflows/release.yml", ["crates/harness/tests/harness_contracts.rs"]],
  // The brands with no integration, held to the marks drawn for them.
  ["pill/client/app/brand-icons/", ["pill/crates/proto/src/page_icon.rs"]],
  ["pill/client/app/src/onboarding/data.ts", ["pill/crates/hub/tests/walls/local_key_gate.rs"]],
  ["pill/client/app/src/route.ts", ["pill/crates/hub/src/sidebar_page_smoke.rs"]],
  ["pill/client/app/src/settings/briefs.ts", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/client/app/src/settings/integrations/catalog.ts", ["pill/crates/hub/src/integrations/tests/catalog.rs"]],
  // The stub-vs-bridge parity test joins the folder with types.ts and bridge.ts (#38183).
  ["pill/client/app/src/sidebar-pages/", ["pill/crates/hub/src/sidebar_page_smoke.rs"]],
  ["pill/client/app/src/sidebar-pages/frame.ts", ["pill/crates/hub/src/sidebar_page_smoke.rs", "pill/crates/hub/tests/sidebar_page_smoke.rs"]],
  ["pill/client/app/src/views/viewHost.ts", ["pill/crates/hub/src/sidebar_page_bridge.rs", "pill/crates/hub/src/sidebar_page_smoke.rs", "pill/crates/hub/src/sidebar_pages.rs"]],
  ["pill/client/sync/test/usage-ticks.json", ["pill/crates/hub/src/usage/tests.rs"]],
  ["pill/crates/hub/src/sandboxes.rs", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/crates/node/src/node.rs", ["crates/harness/tests/harness_contracts.rs"]],
  ["pill/crates/plugin/tests/fixtures/spec2/", ["pill/crates/hub/tests/channels/released_files.rs", "pill/crates/hub/tests/channels/sendblue_spec2.rs", "pill/crates/hub/tests/channels/staged_reads.rs"]],
  ["pill/crates/plugin/tests/fixtures/webhook-channel/", ["pill/crates/hub/src/channels.rs", "pill/crates/hub/tests/channels/channel_actions.rs", "pill/crates/hub/tests/channels/channel_cards.rs", "pill/crates/hub/tests/channels/channel_check.rs", "pill/crates/hub/tests/channels/channel_files.rs", "pill/crates/hub/tests/channels/channel_location.rs", "pill/crates/hub/tests/channels/channel_react.rs", "pill/crates/hub/tests/channels/channel_send.rs", "pill/crates/hub/tests/channels/channel_steer.rs", "pill/crates/hub/tests/channels/channels.rs", "pill/crates/hub/tests/channels/pair_finish_lane.rs", "pill/crates/hub/tests/duplicate_work/call_admission.rs", "pill/crates/hub/tests/nodes/places.rs", "pill/crates/hub/tests/restarts/startup_gate.rs"]],
  // The bridge's test looks each row type's fields up in the protocol's own source, wherever it is.
  ["pill/crates/proto/src/", ["pill/crates/hub/src/sidebar_page_bridge.rs"]],
  ["pill/crates/proto/tests/fixtures/bsk/", ["pill/crates/hub/src/integrations/tests/setup.rs", "pill/crates/node/src/integrations.rs"]],
  ["pill/desktop/Info.plist", ["pill/crates/node/src/update.rs"]],
  ["pill/mobile/test-vectors/ota-verify-vectors.json", ["pill/crates/release/tests/ota_vectors.rs"]],
  ["pill/packaging/macos-node/Info.plist", ["pill/crates/files/src/volumes.rs"]],
  ["pill/packaging/macos-node/en.lproj/InfoPlist.strings", ["pill/crates/node/src/update.rs"]],
  ["pill/plugins/integrations/adeu/pill-plugin.json", ["pill/crates/plugin/tests/argparse_clusters.rs", "pill/crates/plugin/tests/legal_core_builtins.rs"]],
  ["pill/plugins/integrations/agent-browser/AUDIT.md", ["pill/crates/plugin/tests/integration_manifest.rs"]],
  ["pill/plugins/integrations/agent-browser/pill-plugin.json", ["pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/integration_manifest.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/alibaba-cloud/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/alpha-vantage/pill-plugin.json", ["pill/crates/plugin/src/integration.rs"]],
  ["pill/plugins/integrations/amplitude/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/appdrop/pill-plugin.json", ["pill/crates/plugin/tests/exec_helpers.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/apple-calendar/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/macos_wave2d.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/apple-notes/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/apple-reminders/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/macos_wave2d.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/argocd/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/argocd/pill-plugin.json", ["pill/crates/plugin/tests/setup_check_proofs.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/asana/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/attio/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/australia-legislation/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/auto-editor/AUDIT.md", ["pill/crates/plugin/tests/integration_manifest.rs"]],
  ["pill/plugins/integrations/aws/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/aws/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/src/integration.rs", "pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/aws_integration.rs", "pill/crates/plugin/tests/macos_pkg.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/azure/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/azure/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/bamboohr/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/beancount/pill-plugin.json", ["pill/crates/plugin/tests/accounting_books.rs"]],
  ["pill/plugins/integrations/better-stack/pill-plugin.json", ["pill/crates/hub/tests/integration_mcp_triggers.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/hub/tests/plugins/mcp_integrations_bridge.rs", "pill/crates/hub/tests/views/view_contracts_conformance.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/setup_check_proofs.rs"]],
  ["pill/plugins/integrations/betterleaks/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/betterleaks/pill-plugin.json", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/bigcapital/pill-plugin.json", ["pill/crates/plugin/tests/bigcapital_books.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/box/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/browser-use-cloud/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/browser-use-cloud/pill-plugin.json", ["pill/crates/hub/src/integrations/tests/setup.rs", "pill/crates/hub/tests/integration_static_headers.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/hub/tests/retention_e2e.rs", "pill/crates/plugin/tests/custom_host_remote_mcp.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/bruno/", ["pill/crates/plugin/tests/block_dotted_flags.rs"]],
  ["pill/plugins/integrations/bruno/pill-plugin.json", ["pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/buildkite/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/buildkite/pill-plugin.json", ["pill/crates/plugin/src/integration.rs"]],
  ["pill/plugins/integrations/burp-suite/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/burp-suite/pill-plugin.json", ["pill/crates/plugin/tests/argparse_clusters.rs"]],
  ["pill/plugins/integrations/cadquery/pill-plugin.json", ["pill/crates/plugin/tests/design_3d_cad_builtins.rs"]],
  ["pill/plugins/integrations/calendly/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/canada-laws/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/canny/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/canva/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/circleci/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/citeurl/pill-plugin.json", ["pill/crates/plugin/tests/argparse_clusters.rs", "pill/crates/plugin/tests/legal_core_builtins.rs"]],
  ["pill/plugins/integrations/cloudflare/", ["pill/crates/plugin/tests/block_dotted_flags.rs"]],
  ["pill/plugins/integrations/cloudflare/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/node/src/integrations.rs", "pill/crates/plugin/tests/cloudflare_integration.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/coingecko/pill-plugin.json", ["pill/crates/hub/tests/views/view_contracts_conformance.rs"]],
  ["pill/plugins/integrations/comfyui/pill-plugin.json", ["pill/crates/plugin/tests/comfyui_integration.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/confluence/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs", "pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/conftest/", ["pill/crates/plugin/tests/pinned_config_file.rs"]],
  ["pill/plugins/integrations/conftest/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/contabo/", ["pill/crates/plugin/tests/pinned_config_file.rs", "pill/crates/plugin/tests/secret_config_file.rs"]],
  ["pill/plugins/integrations/contabo/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/cosign/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/courtlistener/", ["pill/crates/hub/tests/retention_e2e.rs", "pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/courtlistener/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/datadog/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/defectdojo/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/dependency-track/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/descript/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/dia/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs"]],
  ["pill/plugins/integrations/diff-pdf/pill-plugin.json", ["pill/crates/plugin/tests/macos_wave2d.rs"]],
  ["pill/plugins/integrations/digitalocean/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/digitalocean/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/docker/AUDIT.md", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/docker/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/src/integration.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/dropbox-sign/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/dropbox/", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/dune/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/elevenlabs/", ["pill/crates/plugin/tests/elevenlabs.rs", "pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/emails/pill-plugin.json", ["pill/crates/hub/src/custom_plugins.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/exec_helpers.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/eur-lex/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/european-law/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/exa/pill-plugin.json", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/fal-ai/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/fal-ai/pill-plugin.json", ["pill/crates/plugin/tests/fal_ai_integration.rs"]],
  ["pill/plugins/integrations/ffmpeg/", ["pill/crates/plugin/tests/response_file_expansion.rs"]],
  ["pill/plugins/integrations/ffmpeg/AUDIT.md", ["pill/crates/plugin/tests/integration_manifest.rs"]],
  ["pill/plugins/integrations/ffmpeg/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/figma/pill-plugin.json", ["pill/crates/plugin/tests/design_3d_cad_builtins.rs"]],
  ["pill/plugins/integrations/firebase/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/flighty/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/flyctl/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/forgejo/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/foundry/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/front/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/gcp/AUDIT.md", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/gcp/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/github/pill-plugin.json", ["pill/crates/hub/src/integrations/tests/catalog.rs", "pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/hub/tests/integration_triggers.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/hub/tests/views/view_contracts_conformance.rs", "pill/crates/plugin/src/integration.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/setup_check_proofs.rs"]],
  ["pill/plugins/integrations/gitlab/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/gleif/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/gltf-tools/", ["pill/crates/plugin/tests/block_dotted_flags.rs"]],
  ["pill/plugins/integrations/gltf-tools/pill-plugin.json", ["pill/crates/plugin/tests/design_3d_cad_builtins.rs"]],
  ["pill/plugins/integrations/google-analytics/", ["pill/crates/plugin/tests/mcp_triggers_w3v3b.rs"]],
  ["pill/plugins/integrations/google-analytics/pill-plugin.json", ["pill/crates/hub/tests/oauth_pkce_cli.rs"]],
  ["pill/plugins/integrations/google-places/pill-plugin.json", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/google-search-console/", ["pill/crates/plugin/tests/mcp_triggers_w3v3b.rs"]],
  ["pill/plugins/integrations/google-workspace/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs", "pill/crates/plugin/tests/mcp_triggers_w3v3b.rs"]],
  ["pill/plugins/integrations/google-workspace/pill-plugin.json", ["pill/crates/hub/src/remote_mcp_oauth.rs", "pill/crates/hub/tests/integration_mcp_triggers.rs", "pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/plugin/tests/remote_mcp_oauth.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/schema_validation.rs", "pill/crates/plugin/tests/tier_tools.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/govinfo/pill-plugin.json", ["pill/crates/plugin/tests/legal_core_builtins.rs"]],
  ["pill/plugins/integrations/grafana/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/grafana/pill-plugin.json", ["pill/crates/plugin/tests/tier_tools.rs"]],
  ["pill/plugins/integrations/growthbook/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/growthbook/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/gusto/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/helm/AUDIT.md", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/helm/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/heroku/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/hetzner-cloud/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/honeycomb/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/hostinger/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/hubspot/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/huggingface/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/huggingface/pill-plugin.json", ["pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/imagemagick/", ["pill/crates/plugin/tests/response_file_expansion.rs"]],
  ["pill/plugins/integrations/imagemagick/pill-plugin.json", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/imessage/pill-plugin.json", ["pill/crates/hub/tests/integration_triggers.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/macos_wave2d.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/inbody/AUDIT.md", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/inbody/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/incident-io/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/japan-laws/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/jira/pill-plugin.json", ["pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/plugin/tests/mcp_triggers_w2b.rs", "pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/jupyter/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/integrations/kicad/pill-plugin.json", ["pill/crates/plugin/tests/design_3d_cad_builtins.rs"]],
  ["pill/plugins/integrations/korea-law/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/kubectl/AUDIT.md", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/kubectl/pill-plugin.json", ["pill/crates/plugin/tests/kubectl_integration.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/launchdarkly/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/launchdarkly/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/linear/pill-plugin.json", ["pill/crates/plugin/src/integration.rs", "pill/crates/plugin/tests/mcp_triggers_w2b.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/linode/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/microsoft-365/pill-plugin.json", ["pill/crates/hub/tests/plugins/mcp_integrations_bridge.rs"]],
  ["pill/plugins/integrations/microsoft-sentinel/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/miro/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/mixpanel/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/mlflow/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/integrations/mustang/", ["pill/crates/plugin/tests/response_file_expansion.rs"]],
  ["pill/plugins/integrations/mustang/pill-plugin.json", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/neon/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/netlify/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/netlify/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/new-relic/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/nextcloud-files/pill-plugin.json", ["pill/crates/plugin/tests/nextcloud_files_integration.rs"]],
  ["pill/plugins/integrations/nextcloud-talk/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/notion/pill-plugin.json", ["pill/crates/hub/src/custom_plugins.rs", "pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/hub/tests/integration_triggers.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/tier_tools.rs"]],
  ["pill/plugins/integrations/ocrmypdf/", ["pill/crates/plugin/tests/response_file_expansion.rs"]],
  ["pill/plugins/integrations/openalex/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/integrations/openbao/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/openbao/pill-plugin.json", ["pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/opengrep/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/openscad/pill-plugin.json", ["pill/crates/hub/tests/views/view_contracts_conformance.rs"]],
  ["pill/plugins/integrations/opentimelineio/pill-plugin.json", ["pill/crates/plugin/tests/argparse_clusters.rs"]],
  ["pill/plugins/integrations/opentofu/AUDIT.md", ["pill/crates/plugin/tests/builtin_blocked_flags.rs"]],
  ["pill/plugins/integrations/opentofu/pill-plugin.json", ["pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/osv-scanner/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/osv-scanner/pill-plugin.json", ["pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/pagerduty/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/pagerduty/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/pandadoc/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/pandoc/pill-plugin.json", ["pill/crates/hub/src/files.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/schema_validation.rs", "pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/paypal/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/integrations/pdfcpu/pill-plugin.json", ["pill/crates/plugin/tests/design_3d_cad_builtins.rs"]],
  ["pill/plugins/integrations/pendo/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/perplexity/pill-plugin.json", ["pill/crates/hub/src/custom_plugins.rs", "pill/crates/hub/src/integrations/tests/planning.rs", "pill/crates/hub/src/integrations/tests/setup.rs", "pill/crates/hub/src/integrations/tests/tools.rs", "pill/crates/hub/src/mcp_proxy.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/hub/tests/plugins/mcp_integrations_bridge.rs", "pill/crates/hub/tests/views/view_contracts_conformance.rs", "pill/crates/plugin/tests/schema_validation.rs", "pill/crates/plugin/tests/tier_tools.rs"]],
  ["pill/plugins/integrations/personio/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/planetscale/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/posthog/pill-plugin.json", ["pill/crates/hub/tests/integration_static_headers.rs", "pill/crates/plugin/tests/exec_helpers.rs"]],
  ["pill/plugins/integrations/productboard/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/prowler/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/prowler/pill-plugin.json", ["pill/crates/plugin/tests/argparse_clusters.rs", "pill/crates/plugin/tests/exec_helpers.rs"]],
  ["pill/plugins/integrations/proxmox/AUDIT.md", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/proxmox/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/qpdf/", ["pill/crates/plugin/tests/response_file_expansion.rs"]],
  ["pill/plugins/integrations/qpdf/pill-plugin.json", ["pill/crates/plugin/tests/macos_wave2d.rs"]],
  ["pill/plugins/integrations/quickbooks/pill-plugin.json", ["pill/crates/hub/tests/oauth_broker_cli.rs", "pill/crates/plugin/tests/routine_triggers.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/railway/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/replicate/AUDIT.md", ["pill/crates/plugin/tests/macos_wave2d.rs"]],
  ["pill/plugins/integrations/replicate/pill-plugin.json", ["pill/crates/plugin/tests/replicate_integration.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/resend/pill-plugin.json", ["pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/rippling/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/riverside/", ["pill/crates/plugin/tests/mcp_triggers_w3v3b.rs"]],
  ["pill/plugins/integrations/rootly/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/run-cloud/", ["pill/crates/proto/tests/integration_sessions.rs"]],
  ["pill/plugins/integrations/run-cloud/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs", "pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/runway/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/runway/pill-plugin.json", ["pill/crates/plugin/tests/runway_integration.rs"]],
  // Read to say it is not there yet: whatever lands in it is that test's.
  ["pill/plugins/integrations/safe-docx/", ["pill/crates/plugin/tests/legal_core_builtins.rs"]],
  ["pill/plugins/integrations/samtools/", ["pill/crates/plugin/tests/response_file_expansion.rs"]],
  ["pill/plugins/integrations/samtools/pill-plugin.json", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/sanity/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/sanity/pill-plugin.json", ["pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/sentry/pill-plugin.json", ["pill/crates/plugin/src/integration.rs", "pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/seqkit/", ["pill/crates/plugin/tests/blocked_arg_prefixes.rs"]],
  ["pill/plugins/integrations/seqkit/pill-plugin.json", ["pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/shippo/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/integrations/shopify/", ["pill/crates/plugin/tests/mcp_triggers_w3v3b.rs"]],
  ["pill/plugins/integrations/shopify/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs"]],
  ["pill/plugins/integrations/slack/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs", "pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/splunk/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/splunk/pill-plugin.json", ["pill/crates/hub/tests/integrations/splunk_remote_mcp.rs", "pill/crates/plugin/tests/custom_host_remote_mcp.rs", "pill/crates/plugin/tests/remote_mcp_oauth.rs", "pill/crates/plugin/tests/setup_check_proofs.rs"]],
  ["pill/plugins/integrations/statsig/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/statsig/pill-plugin.json", ["pill/crates/plugin/tests/integrations_product_flags.rs"]],
  ["pill/plugins/integrations/stripe-link/", ["pill/crates/plugin/tests/stripe_link.rs"]],
  ["pill/plugins/integrations/stripe-link/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/stripe/pill-plugin.json", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/supabase/", ["pill/crates/plugin/tests/mcp_triggers_w3g5.rs"]],
  ["pill/plugins/integrations/tailscale/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/tailscale/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/taiwan-laws/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/tectonic/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/integrations/telegram/pill-plugin.json", ["pill/crates/hub/tests/integration_mcp_triggers.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/integration_manifest.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/tesseract-ocr/pill-plugin.json", ["pill/crates/plugin/tests/macos_wave2d.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/integrations/todoist/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_suggest.rs", "pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/trivy/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/trivy/pill-plugin.json", ["pill/crates/plugin/src/integration.rs"]],
  ["pill/plugins/integrations/uber/pill-plugin.json", ["pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/uk-legislation/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/uruguay-impo/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/vanta/", ["pill/crates/plugin/tests/mcp_triggers_w3a.rs"]],
  ["pill/plugins/integrations/vdirsyncer/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/exec_helpers.rs", "pill/crates/plugin/tests/schema_validation.rs", "pill/crates/plugin/tests/whitespace_flag_bypass.rs"]],
  ["pill/plugins/integrations/vercel/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/vultr/", ["pill/crates/plugin/tests/mcp_triggers_w3v3.rs"]],
  ["pill/plugins/integrations/vultr/pill-plugin.json", ["pill/crates/plugin/tests/agent_managed_nodes.rs", "pill/crates/trigger-engine/tests/integration_shipped_triggers.rs"]],
  ["pill/plugins/integrations/wacli/", ["pill/crates/plugin/tests/tier_runtime.rs"]],
  ["pill/plugins/integrations/wacli/pill-plugin.json", ["pill/crates/hub/tests/integration_subscriptions.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/whoop/AUDIT.md", ["pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/whoop/pill-plugin.json", ["pill/crates/hub/tests/oauth_pkce_cli.rs", "pill/crates/plugin/tests/mcp_triggers_w2b.rs"]],
  ["pill/plugins/integrations/women-business-law/", ["pill/crates/plugin/tests/legal_global.rs"]],
  ["pill/plugins/integrations/wp-cli/pill-plugin.json", ["pill/crates/plugin/tests/macos_wave2d.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/xero/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/yara-x/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs"]],
  ["pill/plugins/integrations/your-browser/pill-plugin.json", ["pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/plugin/tests/a3b2_profiles.rs"]],
  ["pill/plugins/integrations/zendesk/pill-plugin.json", ["pill/crates/hub/tests/oauth_pkce_cli.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/zizmor/", ["pill/crates/plugin/tests/int1_cyber_builtins.rs", "pill/crates/plugin/tests/tier_runtime.rs"]],
  ["pill/plugins/integrations/zoho-books/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zoho-cliq/pill-plugin.json", ["pill/crates/hub/tests/oauth_pkce_cli.rs", "pill/crates/plugin/tests/routine_triggers.rs"]],
  ["pill/plugins/integrations/zoho-crm/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zoho-desk/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zoho-mail/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zoho-projects/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zoho-workdrive/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zoom/pill-plugin.json", ["pill/crates/plugin/tests/remote_mcp_oauth.rs"]],
  ["pill/plugins/integrations/zotero/pill-plugin.json", ["pill/crates/plugin/tests/int8b_integrations.rs"]],
  ["pill/plugins/linq/", ["pill/crates/hub/src/channel_check.rs", "pill/crates/hub/src/channels.rs", "pill/crates/plugin/src/bin/pill-linq.rs", "pill/crates/plugin/src/manifest.rs"]],
  ["pill/plugins/photon/", ["pill/crates/hub/src/channel_check.rs", "pill/crates/hub/src/channels.rs", "pill/crates/plugin/src/bin/pill-photon.rs", "pill/crates/plugin/src/manifest.rs"]],
  ["pill/plugins/photon/pill-plugin.json", ["pill/crates/hub/src/cards/channel.rs"]],
  ["pill/plugins/sendblue/", ["pill/crates/hub/src/channels.rs", "pill/crates/hub/src/notifications/tests.rs", "pill/crates/hub/tests/channels/replies.rs", "pill/crates/plugin/src/manifest.rs", "pill/crates/plugin/tests/conformance.rs", "pill/crates/plugin/tests/host.rs", "pill/crates/plugin/tests/schema.rs", "pill/crates/plugin/tests/sendblue.rs"]],
  ["pill/plugins/sendblue/pill-plugin.json", ["pill/crates/hub/src/cards/channel.rs"]],
  ["pill/plugins/telegram/", ["pill/crates/hub/src/channel_check.rs", "pill/crates/hub/src/channels.rs", "pill/crates/plugin/src/manifest.rs", "pill/crates/plugin/tests/telegram.rs"]],
  ["pill/plugins/template-integration/README.md", ["pill/crates/plugin/tests/agent_managed_nodes.rs"]],
  ["pill/plugins/template-integration/icon.svg", ["pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/template-integration/pill-plugin.json", ["pill/crates/hub/src/custom_plugins.rs", "pill/crates/hub/src/integrations/tests/planning.rs", "pill/crates/hub/src/integrations/tests/setup.rs", "pill/crates/hub/src/integrations/tests/tools.rs", "pill/crates/hub/src/integrations/vault_lease.rs", "pill/crates/hub/tests/integration_triggers.rs", "pill/crates/hub/tests/integrations/integrations_proxy.rs", "pill/crates/hub/tests/sandbox_links/vm_files_confinement.rs", "pill/crates/hub/tests/views/view_contracts_conformance.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/plugins/whatsapp/", ["pill/crates/hub/src/channel_check.rs", "pill/crates/hub/src/channels.rs", "pill/crates/plugin/src/manifest.rs", "pill/crates/plugin/tests/whatsapp.rs"]],
  ["pill/scripts/audit-integrations.mjs", ["pill/crates/hub/tests/tools/telemetry.rs", "pill/crates/plugin/tests/integration_manifest.rs", "pill/crates/plugin/tests/mcp_triggers_w3v3b.rs", "pill/crates/plugin/tests/schema_validation.rs"]],
  ["pill/scripts/harness-smoke-install.sh", ["crates/harness/tests/harness_contracts.rs"]],
  ["pill/scripts/install.sh", ["pill/crates/hub/src/config.rs", "pill/crates/plugin/tests/tui/shots.rs", "pill/crates/tui/src/host.rs"]],
  ["pill/scripts/maintainers_allowed_signers", ["pill/crates/release/tests/openssh.rs"]],
  ["pill/scripts/wip-common.sh", ["pill/crates/git-handoff/tests/wip_parity.rs"]],
]);

/**
 * The runtime reads from outside a crate the train leaves to CI on purpose:
 * `[path, readers ("*": any reader), why]`, the path as read (a folder with
 * no trailing `/`), only that path, never what is under it.
 */
export const RUNTIME_READS_LEFT_TO_CI = Object.freeze([
  // Read whole (Catalog::load, manifest sweeps in some 30 pill-plugin and pill-hub targets): the offline audit
  // checks the catalog, and a manifest no test names stays Rust-free off lane A too. One manifest read by name is
  // RUNTIME_READS', but for four pill-plugin tests that each name over 30 of the catalog's 249:
  // builtin_blocked_flags.rs (some 70), integration_manifest.rs (some 110), mcp_triggers_w3b.rs (31) and
  // mcp_triggers_w3c.rs (38), the last two with their AUDIT.md. Their computed joins stay here, left to CI: a
  // change to a manifest only they name plans no test of it.
  ["pill/plugins", "*", "the built-in catalog, read whole"],
  ["pill/plugins/integrations", "*", "the built-in integrations, read whole"],
  ["pill/client/app/src/settings/integrations/roster.gen.ts", ["pill/crates/hub/src/integrations/tests/catalog.rs"], "written from every built-in's manifest, so as they are"],
  ["pill/client/app/src/settings/integrations/said", ["pill/crates/hub/tests/tools/telemetry.rs"], "scanned with the rest of pill/, which is left too"],
  // Joined with install.sh and install.ps1 alone, which COMPILED_IN_ELSEWHERE plans pill-release for.
  ["pill/scripts", ["pill/crates/release-sign/tests/console.rs", "pill/crates/release/tests/cli.rs"], "the installers' folder"],
  // A root joined with a computed path or walked whole: no one file to plan it for.
  ["", ["crates/harness/tests/harness_contracts.rs", "crates/harness/tests/harness_smoke_live.rs", "pill/crates/node/tests/brand_guard.rs"], "the repository, walked or joined with a computed path"],
  ["pill", ["pill/crates/hub/tests/tools/telemetry.rs", "pill/crates/plugin/tests/schema_validation.rs"], "pill/, walked or joined with a computed path"],
  // Git-ignored build output, scanned when built: nothing in the tree to plan.
  ["pill/client/app/dist", ["pill/crates/hub/tests/tools/telemetry.rs"], "the app's build output, scanned only when built"],
]);

/**
 * Whether one of pill/mobile's static checks (`scripts/*.test.mjs`) reads `file`, a path under it: names it,
 * package-relative, in quotes (`read("README.md")`).
 */
export function mobileTestReads(file, fs) {
  if (!file.startsWith(`${MOBILE_PKG}/`)) return false;
  const rel = file.slice(MOBILE_PKG.length + 1);
  const quoted = [`"${rel}"`, `'${rel}'`, `\`${rel}\``];
  return fs.listDir(`${MOBILE_PKG}/scripts`).filter((n) => n.endsWith(".test.mjs")).some((n) => {
    const text = fs.readText(`${MOBILE_PKG}/scripts/${n}`) || "";
    return quoted.some((q) => text.includes(q));
  });
}

/**
 * What pill/mobile's static checks (`scripts/<name>.test.mjs`) read outside it: `[name, paths]`, a path ending in `/` a
 * folder. A change to one plans the checks that read it (planVerification), on every lane. Not all of them, and not the
 * whole of `pill/client/app/src/`: they take three minutes, nearly all of it store-hardening's builds, and the rest a
 * second or two each but ota-compat-guard (some 20 s). The drift guard (MOBILE_READS_GUARD) keeps it whole; what it
 * leaves out on purpose is in MOBILE_READS_NOT_PLANNED.
 */
export const MOBILE_OUTSIDE_READS = Object.freeze([
  ["appearance-contract", ["pill/client/app/src/appearance/color.ts"]],
  ["clipboard-contract", ["pill/client/app/src/platform/native.ts"]],
  ["file-save-contract", ["pill/client/app/src/files/download.ts", "pill/client/app/src/platform/native.ts"]],
  ["oauth-capture-contract", [
    "pill/client/app/public/.well-known/apple-app-site-association",
    "pill/client/app/public/.well-known/assetlinks.json",
    "pill/client/app/src/platform/native.ts",
    "pill/desktop/src/oauth_capture.rs",
  ]],
  ["offstage-contract", ["pill/client/app/src/deliverables/library/nativeStage.ts", "pill/client/app/src/platform/native.ts", "pill/desktop/src/offstage.rs"]],
  // It also walks the web app's and client/sync's sources, through the guard it tests: MOBILE_OTA_COMPAT's own step runs
  // that on a change to any of them. These it reads by name, or loads with that guard (client/app/tools).
  ["ota-compat-guard", [
    ".github/workflows/ci.yml",
    ".github/workflows/release.yml",
    "pill/client/app/src/files/relayStream.ts",
    "pill/client/app/src/platform/native.ts",
    "pill/client/app/tools/list-unit-tests.mjs",
    "pill/client/app/tools/run-directly.mjs",
    "pill/scripts/check-mobile-ota-compat.mjs",
    "pill/scripts/pill-merge-train.mjs",
    "pill/scripts/pill-redpill-release",
  ]],
  ["ota-contract", ["pill/client/app/src/shell/mobileOta.ts", "pill/client/sync/src/client.ts", "pill/crates/release/keys/", "pill/scripts/tests/pack-web-ui.sh"]],
  ["quick-reply-contract", ["pill/client/app/src/platform/native.ts", "pill/client/app/src/platform/quickReply.ts", "pill/desktop/src/notify.rs", "pill/desktop/src/notify/macos.rs"]],
  ["review-contract", ["pill/client/app/src/platform/native.ts"]],
  // The sandbox host page, and the policy the Android app serves it under, word for word.
  ["sandboxed-frames", ["pill/client/app/public/sandbox/frame.html", "pill/crates/hub/src/front.rs"]],
  ["selection-menu-contract", ["pill/client/app/src/platform/native.ts", "pill/client/app/src/platform/types.ts"]],
  ["share-intents-contract", [
    "pill/client/app/src/chat/InAppChat.tsx",
    "pill/client/app/src/craft/capsules.ts",
    "pill/client/app/src/design/pill-dev-mascot-small.svg",
    "pill/client/app/src/design/sprite.svg",
    "pill/client/app/src/dictation/VoiceButton.tsx",
    "pill/client/app/src/platform/bridgeRuntime.ts",
    "pill/client/app/src/platform/deepLink.ts",
    "pill/client/app/src/platform/native.ts",
    "pill/client/app/src/platform/shareHandoff.ts",
    "pill/client/app/src/platform/shareTargetSync.ts",
    "pill/client/app/src/platform/types.ts",
    "pill/client/app/src/shell/BridgeRuntime.tsx",
    "pill/client/app/src/thread/Composer.tsx",
    "pill/client/app/src/thread/RichEditor.tsx",
    "pill/client/app/src/ui.tsx",
  ]],
  ["store-hardening", [
    ".github/workflows/deploy-app-pages.yml",
    ".github/workflows/mirror.yml",
    "THIRD_PARTY_NOTICES.md",
    // The F-Droid repository's page (fdroid/render-site.mjs, scripts/publish-fdroid-repo.sh), which it has made.
    "assets/brand/pill-dev-lockup-on-dark.svg",
    "assets/brand/pill-dev-lockup-on-light.svg",
    "pill/client/app/public/fonts/InstrumentSans-latin.woff2",
    "pill/client/app/public/fonts/JetBrainsMono-latin.woff2",
    "pill/client/app/public/icon-512.png",
    "pill/client/app/src/qr.ts",
    "fastlane/metadata/android/",
    "pill/client/app/public/licenses/",
    "pill/client/app/src/settings/licenses/Licenses.tsx",
    "pill/client/app/src/settings/licenses/catalog.ts",
    "pill/client/app/src/settings/licenses/notices.ts",
    "pill/crates/release/keys/",
    // Run as a program. What that loads from client/app/tools is not listed: ota-compat-guard has it, and this takes
    // three minutes.
    "pill/scripts/check-mobile-ota-compat.mjs",
  ]],
  ["sync-web", ["pill/client/app/index.html", "pill/crates/release/keys/redpill-root.json", "pill/crates/release/keys/root.json"]],
  ["transport-rules", ["pill/desktop/Info.plist"]],
  ["widgets-contract", [
    "pill/client/app/src/design/pill-dev-mascot-small.svg",
    "pill/client/app/src/design/sprite.svg",
    "pill/client/app/src/platform/bridgeRuntime.ts",
    "pill/client/app/src/platform/deepLink.ts",
    "pill/client/app/src/platform/platform.test.mjs",
    "pill/client/app/src/platform/types.ts",
    "pill/client/app/src/shell/BridgeRuntime.tsx",
    "pill/client/app/src/shell/link.ts",
    "pill/client/app/src/shell/widgetLaunch.ts",
    "pill/client/app/src/shell/widgetSync.ts",
    "pill/client/app/src/thread/Composer.tsx",
    "pill/client/app/src/ui.tsx",
  ]],
]);

/**
 * What the drift guard finds a mobile check naming outside pill/mobile that a change to does not plan it for:
 * `[name, path ("*": any), why]`. (native-i18n's are NATIVE_I18N's.)
 */
export const MOBILE_READS_NOT_PLANNED = Object.freeze([
  ["ota-contract", "pill/client/app/index.html", "never read: sync-web.mjs, whose other checks it takes, reads it in one this does not call"],
  ["sprite-glyph", "*", "the brand icon gate runs it, on a change to any file it reads (touchesBrandIcons)"],
  ["store-hardening", "pill/client/app/src/platform/native.ts", "one line, that it names no Google notices: not worth three minutes of every bridge change; CI has it"],
  ["store-hardening", "pill/client/app/index.html", "never read: the F-Droid repository's own index.html has the name"],
  ["store-hardening", "pill/client/app/secrets/index.html", "never read, likewise"],
  ["store-hardening", "pill/scripts/check-brand-icons.mjs", "never read: the test writes a stand-in"],
]);

/**
 * The merge train's test of MOBILE_OUTSIDE_READS against the tree, the name pattern that runs it alone, and the modules
 * outside pill/mobile whose imports it follows from a mobile check: a change to one runs it (planVerification). Those
 * that plan `pill/scripts: node tests`, which has it, are left out; the test holds this list to what it loads.
 */
export const MOBILE_READS_GUARD = Object.freeze({
  test: "pill/scripts/tests/pill-merge-train.test.mjs",
  pattern: "mobile reads drift guard",
  modules: Object.freeze(["assets/brand/icon-system/tools/raster.mjs", "pill/client/app/src/qr.ts"]),
});

/** The mobile checks that read one of `files` from outside pill/mobile (MOBILE_OUTSIDE_READS), package-relative, in its order. */
export function mobileReadersOf(files) {
  return MOBILE_OUTSIDE_READS
    .filter(([, paths]) => files.some((f) => paths.some((p) => (p.endsWith("/") ? f.startsWith(p) : f === p))))
    .map(([name]) => `scripts/${name}.test.mjs`);
}

/**
 * Whether pill/agent-skill's check reads `file`: anything in the package but its README.md (other Markdown can be
 * bundled into pill-agent.mjs, as SKILL.md is); and client/sync's sources, which are bundled too, with the tsconfig.json
 * and package.json esbuild and tsc read for them (a compiler option there changes the built file). That check holds
 * this to all that is bundled (pill/agent-skill/test/inputs-coverage.test.mjs).
 */
export function touchesAgentSkill(file) {
  if (file.startsWith(`${AGENT_SKILL_PKG}/`)) return file !== `${AGENT_SKILL_PKG}/README.md`;
  return file.startsWith("pill/client/sync/src/") || file === "pill/client/sync/tsconfig.json" || file === "pill/client/sync/package.json";
}

/** The reader sources whose tests read `file` at run time (`table`: RUNTIME_READS, but for tests), sorted. */
export function runtimeReadersOf(file, table = RUNTIME_READS) {
  const readers = new Set();
  for (const [path, srcs] of table) {
    if (path.endsWith("/") ? file.startsWith(path) : file === path) for (const src of srcs) readers.add(src);
  }
  return [...readers].sort();
}

/** The nearest folder above `file` with a Cargo.toml, or null (the repository's root is none). */
function crateDirOf(file, fs) {
  let dir = dirname(file);
  while (dir && dir !== "." && !fs.exists(`${dir}/Cargo.toml`)) dir = dirname(dir);
  return dir && dir !== "." ? dir : null;
}

/**
 * The cargo target whose tests run a reader source's (RUNTIME_READS):
 * `{ crate, dir, test }` for `tests/<name>.rs` (or a file of
 * `tests/<name>/main.rs`'s), `{ crate, dir, bin }` for `src/bin/<name>.rs`
 * (or `src/main.rs`, the package's own), `{ crate, dir, lib }` for any other
 * `src/` file, `lib` the filter naming its module (`usage::tests::`; `""`
 * for lib.rs, the whole lib); a module of a crate with no lib is its bin's
 * (all of the bin's tests). A target is named as its Cargo.toml's
 * `[[test]]`/`[[bin]]` table for that file names it (cargoTargetTables).
 * Null for a file that is no target's own (build.rs, `tests/common/`, a file
 * autotests/autobins = false leave out), or one only built with
 * `required-features`: its crate's whole suite runs instead, and the drift
 * guard (readerTargetProblem) asks for what it reads in COMPILED_IN_ELSEWHERE,
 * which plans that crate whole by name, rather than in RUNTIME_READS.
 */
export function runtimeReadTarget(src, fs) {
  const dir = crateDirOf(src, fs);
  if (!dir) return null;
  const crate = crateOf(`${dir}/Cargo.toml`, fs);
  if (!crate) return null;
  const tables = cargoTargetTables(fs.readText(`${dir}/Cargo.toml`) || "");
  // The target whose entry file is `entry`: by its Cargo.toml table (`[[test]]`/`[[bin]]`, path or name), else
  // the one cargo finds itself (`auto`, unless autotests/autobins = false); null for none, or one cargo builds only
  // with features (`required-features`: a filtered run of it fails, the whole suite skips it).
  const named = (kind, entry, auto) => {
    const declared = tables[kind].find((t) => (t.path === null ? cargoDefaultPaths(kind, t.name, crate.name) : [t.path]).includes(entry));
    if (declared) return declared.features ? null : declared.name;
    if (tables[kind === "test" ? "autotests" : "autobins"] === false || tables[kind].some((t) => t.name === auto)) return null;
    return auto;
  };
  const rel = src.slice(dir.length + 1);
  let m = /^tests\/([A-Za-z0-9_-]+)\.rs$/.exec(rel);
  if (m) {
    const test = named("test", rel, m[1]);
    return test ? { crate, dir, test } : null;
  }
  m = /^tests\/([A-Za-z0-9_-]+)\/.+\.rs$/.exec(rel);
  if (m) {
    const entry = [`tests/${m[1]}.rs`, `tests/${m[1]}/main.rs`].find((f) => fs.exists(`${dir}/${f}`));
    const test = entry ? named("test", entry, m[1]) : null;
    return test ? { crate, dir, test } : null;
  }
  const bin = (entry, auto) => {
    const name = named("bin", entry, auto);
    return name ? { crate, dir, bin: name } : null;
  };
  m = /^src\/bin\/([A-Za-z0-9_-]+)(?:\.rs|\/main\.rs)$/.exec(rel);
  if (m) return bin(rel, m[1]);
  if (rel === "src/main.rs") return bin(rel, crate.name);
  if (rel === "src/lib.rs") return { crate, dir, lib: "" };
  m = /^src\/(.+)\.rs$/.exec(rel);
  if (!m || m[1].startsWith("bin/")) return null;
  const module = m[1].replace(/\/mod$/, "").split("/").join("::");
  if (!fs.exists(`${dir}/src/lib.rs`) && fs.exists(`${dir}/src/main.rs`)) return bin("src/main.rs", crate.name);
  return { crate, dir, lib: `${module}::` };
}

/**
 * A Cargo.toml's `[[test]]` and `[[bin]]` tables, `{ name, path, features }`
 * each (`path` as written, normalized; null when cargo infers it; `features`:
 * it has `required-features`), and its `[package]` autotests/autobins (false
 * when turned off, else undefined).
 */
export function cargoTargetTables(text) {
  const out = { test: [], bin: [], autotests: undefined, autobins: undefined };
  let section = null;
  let entry = null;
  for (const raw of text.split("\n")) {
    const line = raw.replace(/\s+#.*$/, "").trim();
    if (line.startsWith("[")) {
      section = line.startsWith("[[") ? line.replace(/\s+/g, "") : line.slice(1, -1).trim();
      entry = section === "[[test]]" || section === "[[bin]]" ? { name: null, path: null, features: false } : null;
      if (entry) out[section.slice(2, -2)].push(entry);
      continue;
    }
    const kv = /^([\w-]+)\s*=\s*(.*)$/.exec(line);
    if (!kv) continue;
    const str = /^"([^"]*)"$/.exec(kv[2]);
    if (entry) {
      if (kv[1] === "name" && str) entry.name = str[1];
      else if (kv[1] === "path" && str) entry.path = str[1].replace(/^\.\//, "");
      else if (kv[1] === "required-features" && !/^\[\s*\]$/.test(kv[2])) entry.features = true;
    } else if (section === "package" && (kv[1] === "autotests" || kv[1] === "autobins") && kv[2] === "false") out[kv[1]] = false;
  }
  return out;
}

/** Where cargo looks for a `[[test]]`/`[[bin]]` table's file when it names none. */
function cargoDefaultPaths(kind, name, packageName) {
  if (kind === "test") return [`tests/${name}.rs`, `tests/${name}/main.rs`];
  return [`src/bin/${name}.rs`, `src/bin/${name}/main.rs`, ...(name === packageName ? ["src/main.rs"] : [])];
}

/** Folders whose files a crate compiles in (include_str!, include_bytes!, migrate!): never "docs", Markdown included. */
export const COMPILED_IN_DIRS = /(^|\/)(assets|fixtures|templates|migrations|schemas|fonts|keys|prompts)\//;

/**
 * Files their own crate compiles in though their kind never is
 * (neverCompiledIn): Pill.app's entitlements, which a test in pill-desktop's
 * permissions.rs holds to the four it needs, and the vendored keepass's
 * README, its crate docs.
 */
export const COMPILED_IN_FILES = Object.freeze(["pill/desktop/Pill.entitlements", "pill/vendor/keepass/README.md"]);

/**
 * A file in a crate that is never compiled in: its Markdown docs, git's own
 * ignore/attributes files, and codesigning entitlements (read by
 * macos-sign.sh, checked by the pill-deploy suite and the signing scripts'
 * tests: PILL_DEPLOY_SURFACE, SIGN_MACOS_SURFACE, ENTITLEMENTS_SURFACE).
 * Anything under a compiled-in folder (COMPILED_IN_DIRS: `assets/`,
 * `fixtures/`, `templates/`, ...) is compiled in, Markdown too (zeron-engine's
 * `assets/plugin-guides/*.md`), and so is a file COMPILED_IN_FILES names.
 */
export function neverCompiledIn(file) {
  if (COMPILED_IN_DIRS.test(file) || COMPILED_IN_FILES.includes(file)) return false;
  return /\.(md|mdx|markdown)$/i.test(file) || /(^|\/)\.git(ignore|attributes)$/.test(file) || /\.entitlements$/.test(file);
}

/**
 * Whether a change to `file` plans the clippy and tests of the crate it is in:
 * Rust sources, manifests and build scripts, anything under `src/`, `tests/`,
 * `benches/` or `examples/` (Markdown an include_str! beside lib.rs reads
 * too), and any other file but what is never compiled in (neverCompiledIn):
 * assets, fixtures, templates, migrations, schemas, fonts... are compiled in
 * (include_bytes!, include_str!, sqlx::migrate!, tauri-build). The drift guard
 * (COMPILED_IN_GUARD) holds every file a crate compiles in of its own to this.
 */
export function plansOwnCrate(file) {
  return /\.(rs|toml)$|(^|\/)Cargo\.lock$/.test(file) || /(^|\/)(src|tests|benches|examples)\//.test(file) || !neverCompiledIn(file);
}

/**
 * JSON with comments, as tsconfig.json is (JSONC): `//` and block comments
 * and trailing commas are dropped (never inside a string) before
 * `JSON.parse`. Null when it still is not JSON.
 */
export function parseJsonc(text) {
  if (typeof text !== "string") return null;
  const src = text.replace(/^\uFEFF/, "");
  // Comments out, strings kept whole.
  let out = "";
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (c === '"') {
      let j = i + 1;
      while (j < src.length && src[j] !== '"') j += src[j] === "\\" ? 2 : 1;
      out += src.slice(i, j + 1);
      i = j;
    } else if (c === "/" && src[i + 1] === "/") {
      while (i < src.length && src[i] !== "\n") i++;
      out += "\n";
    } else if (c === "/" && src[i + 1] === "*") {
      const end = src.indexOf("*/", i + 2);
      i = end < 0 ? src.length : end + 1;
      out += " ";
    } else out += c;
  }
  // Trailing commas out: a comma whose next non-space character closes an object or array.
  let clean = "";
  for (let i = 0; i < out.length; i++) {
    const c = out[i];
    if (c === '"') {
      let j = i + 1;
      while (j < out.length && out[j] !== '"') j += out[j] === "\\" ? 2 : 1;
      clean += out.slice(i, j + 1);
      i = j;
      continue;
    }
    if (c === ",") {
      let j = i + 1;
      while (j < out.length && /\s/.test(out[j])) j++;
      if (out[j] === "}" || out[j] === "]") continue;
    }
    clean += c;
  }
  try {
    return JSON.parse(clean);
  } catch {
    return null;
  }
}

/**
 * Whether `files` touch what the prebuilt Office WASM is built from (see
 * client-wasm-sources.sh: crates/office and crates/office-wasm, pill/'s
 * Cargo.toml and Cargo.lock, the repository's rust-toolchain.toml) or the
 * prebuilt files themselves.
 */
export function touchesOfficeWasm(files) {
  return files.some(
    (f) =>
      /^pill\/crates\/office(-wasm)?\//.test(f) ||
      f === "rust-toolchain.toml" ||
      f === "pill/Cargo.toml" ||
      f === "pill/Cargo.lock" ||
      f.startsWith(OFFICE_WASM_PREBUILT),
  );
}

/**
 * Whether `files` touch what the prebuilt PDF WASM is built from or by
 * (anything in crates/pdf-wasm, its scripts and smoke test too, but what is
 * neverCompiledIn; the repository's rust-toolchain.toml) or the prebuilt files
 * themselves. The crate is a workspace of its own, so pill/'s Cargo.toml and
 * Cargo.lock don't count.
 */
export function touchesPdfWasm(files) {
  return files.some((f) => (f.startsWith("pill/crates/pdf-wasm/") && !neverCompiledIn(f)) || f === "rust-toolchain.toml" || f.startsWith(PDF_WASM_PREBUILT));
}

/**
 * Whether `files` touch the app's companion font, the script and pins that make
 * it, the Instrument Sans it is measured against, or what companion-font.sh
 * runs.
 */
export function touchesCompanionFont(files) {
  return files.some(
    (f) =>
      f === COMPANION_FONT ||
      f === "pill/scripts/ci/setup-uv.sh" ||
      f.startsWith("pill/client/app/tools/fonts/instrument-companion.") ||
      /^pill\/client\/app\/public\/fonts\/InstrumentSans-(?:companion|latin)\.woff2$/.test(f),
  );
}

/**
 * Whether `files` touch the licence texts and notices the client ships
 * (public/licenses), what they are copies of (client-licenses.mjs says which:
 * the repository's notices, and the texts beside the fonts and the PDF
 * engine's data), or that script.
 */
export function touchesClientLicenses(files) {
  return files.some(
    (f) =>
      f === "THIRD_PARTY_NOTICES.md" ||
      f === "NOTICE" ||
      f === CLIENT_LICENSES ||
      f.startsWith("pill/client/app/public/licenses/") ||
      /^pill\/(?:client\/app\/(?:public|src\/deliverables\/office)\/fonts|crates\/pdf-wasm\/assets(?:\/stamp-fonts)?)\/(?:OFL|LICENSE)-[^/]+\.txt$/.test(f),
  );
}

/** What the brand icon gate reads whole, folder by folder, with the tools it runs. */
const BRAND_ICON_PATHS = Object.freeze([
  "assets/brand/",
  "pill/client/app/",
  "pill/mobile/",
  "pill/desktop/",
  "pill/plugins/",
  "pill/crates/hub/src/in_app.rs",
  "pill/crates/hub/stock_views/",
  "pill/crates/release-sign/src/",
  "pill/docs/plugins/pill-plugin.schema.json",
  "pill/scripts/audit-integrations.mjs",
  BRAND_ICONS,
]);
/** Where it looks for drawings in code that seldom holds any: such a file counts only when it draws, or did. */
const BRAND_ICON_CODE = Object.freeze(["pill/crates/hub/src/", "pill/crates/node/src/"]);

/**
 * Whether the brand icon gate could answer otherwise for `files`: anything in BRAND_ICON_PATHS, and of the hub's and the
 * node's own code only a file the audit itself finds a drawing in (drawingsIn, of any kind; an .svg is one whole), or
 * that BRAND_ICONS_OUTSIDE names (its drawing may have just gone). So most Rust batches neither run it nor share its
 * key with a web one (reverifyOverlap).
 */
export function touchesBrandIcons(files, fs) {
  if (files.some((f) => BRAND_ICON_PATHS.some((p) => (p.endsWith("/") ? f.startsWith(p) : f === p)))) return true;
  const code = files.filter((f) => BRAND_ICON_CODE.some((p) => f.startsWith(p)));
  if (code.length === 0) return false;
  const outside = fs.readText(BRAND_ICONS_OUTSIDE) || "";
  return code.some((f) => f.endsWith(".svg") || outside.includes(`"${f}"`) || drawingsIn(f, fs.readText(f) || "").length > 0);
}

/**
 * The sibling JS packages `pkg` builds against, deepest first: a
 * `compilerOptions.paths` target in its tsconfig.json (`"@pill/sync":
 * ["../sync/src/index.ts"]`) or a `file:../<name>` dependency in its
 * package.json, wherever `<parent>/<name>/package.json` exists (the
 * tsconfig read as JSONC: parseJsonc). Their own siblings come too (once each). Their node_modules are prepared before the
 * package's steps run: a sibling's sources import its own dependencies.
 */
export function siblingPackages(pkg, fs, seen = new Set([pkg])) {
  const parent = dirname(pkg);
  const names = [];
  const add = (rel) => {
    const m = /^\.\.\/([^/]+)(?:\/|$)/.exec(String(rel || "").replace(/^file:/, ""));
    if (m && !names.includes(m[1])) names.push(m[1]);
  };
  // tsconfig.json is JSONC: comments and trailing commas are allowed there.
  const paths = parseJsonc(fs.readText(`${pkg}/tsconfig.json`))?.compilerOptions?.paths || {};
  for (const targets of Object.values(paths)) for (const target of Array.isArray(targets) ? targets : [targets]) add(target);
  const manifest = fs.readJson(`${pkg}/package.json`) || {};
  for (const field of ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"]) {
    for (const spec of Object.values(manifest[field] || {})) if (String(spec).startsWith("file:")) add(spec);
  }
  const out = [];
  for (const name of names) {
    const sibling = `${parent}/${name}`;
    if (seen.has(sibling) || !fs.exists(`${sibling}/package.json`)) continue;
    seen.add(sibling);
    for (const deeper of siblingPackages(sibling, fs, seen)) if (!out.includes(deeper)) out.push(deeper);
    out.push(sibling);
  }
  return out;
}

/**
 * Workspace manifests at `root` and up to two folders below it, and any of
 * SEPARATE_WORKSPACES under `root` however deep (pill-node's, three folders
 * below the repository's root). Not one folder deeper for all: that would
 * take in pdf-wasm, which builds for wasm32 only.
 */
export function workspacesUnder(root, fs) {
  const out = [];
  const at = (dir) => (dir === "." ? "Cargo.toml" : `${dir}/Cargo.toml`);
  const visit = (dir, depth) => {
    const manifest = at(dir);
    if (fs.exists(manifest) && /^\[workspace\]/m.test(fs.readText(manifest) || "")) out.push(manifest);
    if (depth === 2) return;
    for (const name of fs.listDir(dir)) {
      if (name.startsWith(".") || name === "node_modules" || name === "target") continue;
      const sub = dir === "." ? name : `${dir}/${name}`;
      if (fs.listDir(sub).length > 0) visit(sub, depth + 1);
    }
  };
  visit(root, 0);
  const prefix = `${root.replace(/\/+$/, "")}/`;
  for (const { manifest } of SEPARATE_WORKSPACES) {
    if (root !== "." && !manifest.startsWith(prefix)) continue;
    if (!out.includes(manifest) && fs.exists(manifest) && /^\[workspace\]/m.test(fs.readText(manifest) || "")) out.push(manifest);
  }
  return out.sort();
}

/**
 * A client package's tests kept beside the code they test (`src/`, at any
 * depth) that no file in its `test/` imports, sorted, as the app's
 * tools/list-unit-tests.mjs has them: an imported one runs there. Not
 * MOBILE_OLD_APP's, which has a step of its own.
 */
export function unwrappedSrcTests(pkg, fs) {
  const found = [];
  const visit = (dir) => {
    for (const name of fs.listDir(`${pkg}/${dir}`)) {
      if (name.endsWith(".test.mjs")) found.push(`${dir}/${name}`);
      // Only a folder's name has no dot: a listing for each file would be a git process each (gitTreeFs).
      else if (!name.includes(".")) visit(`${dir}/${name}`);
    }
  };
  visit("src");
  if (found.length === 0) return found;
  const wrapped = new Set();
  for (const t of fs.listDir(`${pkg}/test`).filter((n) => n.endsWith(".test.mjs"))) {
    for (const [, path] of (fs.readText(`${pkg}/test/${t}`) || "").matchAll(/^import\s[^"';]*["']\.\.\/(src\/[^"']+\.test\.mjs)["']/gm)) wrapped.add(path);
  }
  return found.filter((t) => !wrapped.has(t) && !(pkg === MOBILE_OLD_APP.pkg && t === MOBILE_OLD_APP.test)).sort();
}

/** How a test in `src/` names a source (both from the package, the source without its extension): from `src/`, as test/ts.mjs's load() takes it, or from itself. */
function srcTestNames(test, source) {
  const own = relative(dirname(test), source);
  return [source.slice("src/".length), own.startsWith(".") ? own : `./${own}`];
}

/**
 * The packages of the workspace at `manifest`, sorted: its own, if it has
 * one, and those in the folders below it, but for a nested workspace's
 * (pill-node's vm/krun, and vm/krun/krunfw in it).
 */
export function workspaceMembers(manifest, fs) {
  const names = new Set();
  const visit = (dir, top) => {
    const text = fs.readText(dir === "." ? "Cargo.toml" : `${dir}/Cargo.toml`) || "";
    if (!top && /^\[workspace\]/m.test(text)) return;
    const name = packageName(text);
    if (name) names.add(name);
    for (const entry of fs.listDir(dir)) {
      if (entry.startsWith(".") || entry === "node_modules" || entry === "target") continue;
      visit(dir === "." ? entry : `${dir}/${entry}`, false);
    }
  };
  visit(dirname(manifest), true);
  return [...names].sort();
}

/**
 * The packages the workspace at `manifest` lists as `members` by folder,
 * sorted, read without listing any folder. A glob is passed over, as is a
 * member cargo adds by itself (a path dependency under the root): a name here
 * is a member, but a member may not be here.
 */
function listedMembers(manifest, fs) {
  const text = (fs.readText(manifest) || "").replace(/#.*$/gm, "");
  const list = /^members\s*=\s*\[([^\]]*)\]/m.exec(text)?.[1] || "";
  const dirs = [...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]).filter((d) => !/[*?[]/.test(d));
  return dirs.map((d) => packageName(fs.readText(join(dirname(manifest), d, "Cargo.toml")) || "")).filter(Boolean).sort();
}

/**
 * The local (path) crates a workspace links, itself included, sorted: the
 * packages of the Cargo.lock beside `manifest` that name no `source`. Cargo
 * resolved them, so transitive ones are in it (pill-platform, through
 * pill-files), and its dependencies' own dev-dependencies are not. A crate a
 * branch newly links reaches it through a change to one already here, whose
 * `--locked` check then fails on the stale lock.
 */
export function lockedPathCrates(manifest, fs) {
  const lock = fs.readText(manifest.replace(/Cargo\.toml$/, "Cargo.lock")) || "";
  const names = new Set();
  for (const table of lock.split(/^\[\[package\]\]\s*$/m).slice(1)) {
    const name = /^name = "([^"]+)"/m.exec(table);
    if (name && !/^source = /m.test(table)) names.add(name[1]);
  }
  return [...names].sort();
}

/**
 * Every crate the packages `from` link, directly or through others, sorted,
 * by the Cargo.lock beside `manifest`; one of `from` is in it only where
 * another links it. Several versions of a crate count as one.
 */
export function lockedReach(manifest, from, fs) {
  const lock = fs.readText(manifest.replace(/Cargo\.toml$/, "Cargo.lock")) || "";
  const links = new Map();
  for (const table of lock.split(/^\[\[package\]\]\s*$/m).slice(1)) {
    const name = /^name = "([^"]+)"/m.exec(table)?.[1];
    if (!name) continue;
    if (!links.has(name)) links.set(name, new Set());
    // Each `"name"`, `"name version"` or `"name version (source)"`.
    const list = /^dependencies = \[([^\]]*)\]/m.exec(table)?.[1] || "";
    for (const m of list.matchAll(/"([^"\s]+)[^"]*"/g)) links.get(name).add(m[1]);
  }
  const reached = new Set();
  const queue = [...from];
  while (queue.length > 0) {
    for (const dep of links.get(queue.pop()) || []) {
      if (reached.has(dep)) continue;
      reached.add(dep);
      queue.push(dep);
    }
  }
  return [...reached].sort();
}

/** The keys of a plan's steps (see planVerification). */
export function stepKeys(steps) {
  return new Set(steps.flatMap((s) => s.keys || [s.name.replace(/ \(\d+\)$/, "")]));
}

/** A key two plans share, or null. */
export function sharedKey(a, b) {
  for (const k of a) if (b.has(k)) return k;
  return null;
}

/**
 * The keys a plan's steps are re-verified for when main moves under it
 * (needsReverify): stepKeys without `scripts:compiled-in`. Each side passed
 * the drift guard on its own, and the guard reads only the tree's Rust and
 * the tables in pill/scripts, so two Rust changes cannot turn it red
 * together: an include one adds that the other's table edit drops is a
 * `scripts:node` change on that side (reverifyOverlap), and a deleted or
 * changed included file plans its consumers' `rust:<ws>`. Kept, it would
 * tie any two Rust batches together, a workspace apart.
 */
export function reverifyKeys(steps) {
  const keys = stepKeys(steps);
  keys.delete("scripts:compiled-in");
  return keys;
}

/**
 * The key for which main's move overlaps a batch's checks, or null:
 * reverifyKeys they share, or the drift guard's own (`scripts:compiled-in`)
 * when one side runs the guard for its Rust and the other edits what it
 * checks against (`scripts:node`: COMPILED_IN_ELSEWHERE, RUNTIME_READS, the
 * guard's test); likewise the mobile reads' guard (`scripts:mobile-reads`)
 * and the hub's words (`scripts:hub-words`: HANDOFF_GONE, PUSH_NOT_ALLOWED).
 */
export function reverifyOverlap(a, b) {
  const shared = sharedKey(reverifyKeys(a), reverifyKeys(b));
  if (shared) return shared;
  const ka = stepKeys(a);
  const kb = stepKeys(b);
  const cross = (guard) => (ka.has(guard) && kb.has("scripts:node")) || (kb.has(guard) && ka.has("scripts:node"));
  return ["scripts:compiled-in", "scripts:mobile-reads", "scripts:hub-words"].find(cross) ?? null;
}

/** The nearest crate holding `file`: its package name and the workspace manifest cargo is run against. */
export function crateOf(file, fs) {
  let dir = dirname(file);
  while (dir && dir !== ".") {
    const manifest = `${dir}/Cargo.toml`;
    if (fs.exists(manifest)) {
      const text = fs.readText(manifest) || "";
      const name = packageName(text);
      if (name) return { name, workspace: workspaceOf(dir, text, fs) };
      return null; // a virtual workspace root
    }
    dir = dirname(dir);
  }
  return null;
}

/** `name` in a Cargo.toml's `[package]` table, or null. */
export function packageName(text) {
  let inPackage = false;
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line.startsWith("[")) inPackage = line === "[package]";
    else if (inPackage) {
      const m = /^name\s*=\s*"([^"]+)"/.exec(line);
      if (m) return m[1];
    }
  }
  return null;
}

function workspaceOf(crateDir, crateText, fs) {
  if (/^\[workspace\]/m.test(crateText)) return `${crateDir}/Cargo.toml`;
  let dir = dirname(crateDir);
  while (true) {
    const manifest = dir === "." ? "Cargo.toml" : `${dir}/Cargo.toml`;
    if (fs.exists(manifest) && /^\[workspace\]/m.test(fs.readText(manifest) || "")) return manifest;
    if (dir === "." || dir === "/" || !dir) break;
    dir = dirname(dir);
  }
  return `${crateDir}/Cargo.toml`;
}

function sh(word) {
  return /^[A-Za-z0-9_./=,:@+-]+$/.test(word) ? word : `'${String(word).replace(/'/g, `'\\''`)}'`;
}

/** The `fs` planVerification reads, over a checked-out directory. */
export function treeFs(dir) {
  return {
    exists: (p) => existsSync(join(dir, p)),
    readText: (p) => {
      try {
        return readFileSync(join(dir, p), "utf8");
      } catch {
        return null;
      }
    },
    readJson: (p) => {
      try {
        return JSON.parse(readFileSync(join(dir, p), "utf8"));
      } catch {
        return null;
      }
    },
    listDir: (p) => {
      try {
        return readdirSync(join(dir, p)).sort();
      } catch {
        return [];
      }
    },
  };
}

function sha256(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

function lstatOrNull(path) {
  try {
    return lstatSync(path);
  } catch {
    return null;
  }
}

function sameFile(a, b) {
  return existsSync(a) && existsSync(b) && readFileSync(a).equals(readFileSync(b));
}

/**
 * Makes `<pkg>/node_modules` in the checkout `dir` match its lockfile before
 * a JS step runs. An install is stamped with the lockfile's SHA-256
 * (`node_modules/.merge-train-lockhash`), so a bisect prefix or re-verify on
 * another lockfile installs again instead of building against the wrong deps.
 * With `warm`, an absent node_modules is linked from the runner's own checkout
 * when the lockfiles are the same and no fresh install is asked for. A link is
 * always removed before `npm ci`, which never runs through it into the
 * runner's install.
 */
export function prepareNodeModules({ repo, dir, pkg, forceCi = false, warm = true, ciCmd = "npm ci --no-audit --no-fund", env, timeoutMs = 30 * 60_000 }) {
  const nm = join(dir, pkg, "node_modules");
  const lock = join(dir, pkg, "package-lock.json");
  const hash = existsSync(lock) ? sha256(readFileSync(lock)) : "no-lockfile";
  const source = join(repo, pkg, "node_modules");
  const sameAsRunner = () => resolve(repo) !== resolve(dir) && sameFile(join(repo, pkg, "package-lock.json"), lock);
  let stat = lstatOrNull(nm);
  if (stat?.isSymbolicLink()) {
    if (!forceCi && warm && sameAsRunner()) return { ok: true, how: "linked" };
    unlinkSync(nm);
    stat = null;
  }
  if (stat && !forceCi) {
    let stamp = null;
    try {
      stamp = readFileSync(join(nm, LOCKHASH_FILE), "utf8").trim();
    } catch {}
    if (stamp === hash) return { ok: true, how: "stamped" };
  }
  if (!stat && !forceCi && warm && existsSync(source) && sameAsRunner()) {
    symlinkSync(source, nm, "dir");
    return { ok: true, how: "linked" };
  }
  const res = run("sh", ["-c", ciCmd], { cwd: join(dir, pkg), env, replaceEnv: true, timeoutMs, group: true });
  if (res.code !== 0) return { ok: false, how: "install", res };
  mkdirSync(nm, { recursive: true });
  writeFileSync(join(nm, LOCKHASH_FILE), `${hash}\n`);
  return { ok: true, how: "installed", res };
}

/** The steps named `name`, or of the same kind (`... node tests (27)` matches `... node tests (25)`). */
function pickSteps(steps, name) {
  const exact = steps.filter((s) => s.name === name);
  if (exact.length) return exact;
  const kind = (n) => n.replace(/ \(\d+\)$/, "");
  return steps.filter((s) => kind(s.name) === kind(name));
}

/**
 * The default verifier: checks out `tip`, plans from the files `base..tip`
 * changed (or from `files` when given: how main itself is checked against a
 * branch's plan), runs each step (only `onlyStep`'s when given and planned);
 * the first failure stops it. Steps run with buildVerifyEnv plus
 * PILL_MERGE_TRAIN_{BASE,TIP,LANE,FILES}.
 */
export function makeVerifier({ git, worktree, opts, log }) {
  let n = 0;
  return ({ tip, base, files: given = null, onlyStep = null, docOnly: givenDocs = null }) => {
    const dir = worktree.checkout(tip);
    const files = given ?? changedFiles(git, base, tip);
    const docOnly = givenDocs ?? docOnlyRust(git, base, tip, files);
    let steps = opts.verifyCmd ? [{ name: "verify-cmd", cwd: ".", cmd: opts.verifyCmd, keys: ["verify-cmd"] }] : planVerification(files, treeFs(dir), { lane: opts.lane, docOnly });
    if (onlyStep) {
      const only = pickSteps(steps, onlyStep);
      if (only.length) steps = only;
    }
    const name = `verify-${String(++n).padStart(2, "0")}-${tip.slice(0, 10)}`;
    const logFile = join(opts.logDir, `${name}.log`);
    // The file list always goes in a file; inline only while small (one variable over 128 KiB is E2BIG on Linux).
    const filesFile = join(opts.logDir, `${name}.files`);
    const joined = files.join("\n");
    writeFileSync(filesFile, joined ? `${joined}\n` : "");
    const env = buildVerifyEnv(process.env, {
      CI: "1",
      PILL_MERGE_TRAIN_BASE: base,
      PILL_MERGE_TRAIN_TIP: tip,
      PILL_MERGE_TRAIN_LANE: opts.lane || "",
      PILL_MERGE_TRAIN_FILES_FILE: filesFile,
      ...(Buffer.byteLength(joined, "utf8") <= INLINE_FILES_MAX ? { PILL_MERGE_TRAIN_FILES: joined } : {}),
    });
    let text = `# verify ${base.slice(0, 10)}..${tip.slice(0, 10)} (${files.length} files${onlyStep ? `, only ${onlyStep}` : ""})\n`;
    if (steps.length === 0) {
      text += "# nothing to check for these paths\n";
      writeFileSync(logFile, text);
      return { ok: true, steps: [], logFile };
    }
    const failure = (stepName, res) => {
      writeFileSync(logFile, text);
      return { ok: false, failed: stepName, steps, docOnly, logFile, tail: failureTail(res), code: res.code, signal: res.signal, timedOut: res.timedOut, infra: res.infra };
    };
    const prepared = new Set();
    for (const step of steps) {
      for (const pkg of step.pkg ? step.prepPkgs || [step.pkg] : []) {
        if (prepared.has(pkg)) continue;
        prepared.add(pkg);
        const forceCi = steps.some((s) => s.pkg === pkg && s.forceCi);
        const p = prepareNodeModules({ repo: git.repo, dir, pkg, forceCi, warm: opts.warmNodeModules !== false, ciCmd: opts.npmCiCmd, env });
        text += `\n## ${pkg}: node_modules ${p.how}${p.res ? ` (exit ${p.res.code})\n${p.res.stdout}${p.res.stderr}` : "\n"}`;
        if (!p.ok) return failure(`${pkg}: npm ci`, p.res);
      }
      log(`verify: ${step.name}`);
      const started = Date.now();
      const res = run("sh", ["-c", step.cmd], { cwd: join(dir, step.cwd), timeoutMs: opts.stepTimeoutMs ?? 60 * 60_000, env, replaceEnv: true, group: true });
      text += `\n## ${step.name} (exit ${res.code}${res.timedOut ? ", timed out" : res.signal ? `, ${res.signal}` : ""}, ${Math.round((Date.now() - started) / 1000)}s)\n$ ${step.cmd}\n${res.stdout}${res.stderr}${res.error ? `\n${res.error.message || res.error}\n` : ""}`;
      if (res.code !== 0) return failure(step.name, res);
    }
    writeFileSync(logFile, text);
    return { ok: true, steps, logFile };
  };
}

// ---------------------------------------------------------------------------
// boat-warm: one kept, TTL-bounded boat.dev sandbox per lane

/**
 * The `fs` planVerification reads, over a commit's tree (no checkout). Each
 * read throws when git fails (treeEntries): a file taken for missing drops its
 * check from the plan, and a red branch could merge with it never run.
 */
export function gitTreeFs(git, rev) {
  const lists = new Map();
  /** What is in folder `dir`: name -> type. */
  const list = (dir) => {
    if (!lists.has(dir)) lists.set(dir, new Map(treeEntries(git, rev, dir === "." ? dir : `${dir}/`).map((e) => [basename(e.name), e.type])));
    return lists.get(dir);
  };
  const blob = (path) => {
    const p = normalize(path);
    if (p.endsWith("/")) return null; // names a folder, as it does in a checkout, even where a file has that name
    const args = ["cat-file", "blob", `${rev}:${p}`];
    const res = askGit(git, args);
    if (res.code === 0) return res.stdout;
    // No file there, or a git that failed: its folder says which (most often listed already, or about to be).
    if (list(dirname(p)).get(basename(p)) === "blob") throw new Error(`git ${args.join(" ")} failed: ${res.stderr.trim()}`);
    return null;
  };
  return {
    exists: (p) => hasPath(git, rev, p),
    readText: blob,
    readJson: (p) => {
      const text = blob(p);
      if (text === null) return null;
      try {
        return JSON.parse(text);
      } catch {
        return null;
      }
    },
    listDir: (p) => [...list(normalize(p || ".").replace(/(.)\/+$/, "$1")).keys()].sort(),
  };
}

/** Where a lane's warm sandbox is remembered: `<state-dir>/warm-sandbox-<lane>.json`. */
export function warmStateFile(stateDir, lane) {
  return join(stateDir, `warm-sandbox-${lane}.json`);
}

/** The local ref holding a lane's snapshot chain (one commit per tree sent to its sandbox). */
export function warmRef(lane) {
  return `refs/merge-train/warm/${lane}`;
}

function readWarmState(file) {
  try {
    const state = JSON.parse(readFileSync(file, "utf8"));
    return state && typeof state.sandboxId === "string" && state.sandboxId ? state : null;
  } catch {
    return null;
  }
}

/** A Rust step (cargo): run beside, not after, the JS/client/integrations/scripts steps. */
const isRustStep = (step) => (step.keys || []).some((k) => k.startsWith("rust:")) || step.name.startsWith("rust:");

/**
 * What a warm job runs, in order: each planned step, with an `npm ci` entry
 * before the first step of a JS package for it and each sibling it builds
 * against (`prepPkgs`; `<pkg>: npm ci`, as the local verifier names it), split into two groups (`rust` and `other`) run side by
 * side when both have steps.
 */
export function warmEntries(steps) {
  const entries = [];
  const prepared = new Set();
  for (const step of steps) {
    const group = isRustStep(step) ? "rust" : "other";
    for (const pkg of step.pkg ? step.prepPkgs || [step.pkg] : []) {
      if (prepared.has(pkg)) continue;
      prepared.add(pkg);
      const forceCi = steps.some((s) => s.pkg === pkg && s.forceCi);
      entries.push({ name: `${pkg}: npm ci`, kind: "npm", pkg, forceCi, group, cwd: pkg });
    }
    entries.push({ name: step.name, kind: "step", cmd: step.cmd, cwd: step.cwd || ".", group });
  }
  if (!entries.some((e) => e.group === "rust") || !entries.some((e) => e.group === "other")) for (const e of entries) e.group = "all";
  entries.forEach((e, i) => (e.id = i));
  return entries;
}

function shq(word) {
  return `'${String(word).replace(/'/g, `'\\''`)}'`;
}

/** A job's own folder name inside the work folder (boat.dev keeps one work folder per sandbox and only ever adds to it). */
export function warmJobDirName(now = Date.now()) {
  return `mt-job-${now}-${randomBytes(4).toString("hex")}`;
}

/**
 * The script a warm job runs (`bash <job dir>/run.sh`). Every file a job is
 * sent sits in its own job folder (`here`): boat.dev runs each job of a kept
 * sandbox in one work folder and unpacks each upload over the last, so
 * nothing is ever read from a folder another job left. Older job folders are
 * removed first. It makes the checkout `<root>/train` (a git repository of
 * the lane's snapshot chain; `<root>` falls back to `$HOME/merge-train-warm`
 * when it cannot be made, even with `sudo -n`; said as `MERGE_TRAIN_ROOT
 * <root>`) if new, fetches the bundle into `refs/train/tip` and checks it
 * out, says `MERGE_TRAIN_SYNCED <commit>`, and then:
 * - `mode: "bootstrap"`: installs the Rust tools (boat-rust-tools.sh);
 * - `mode: "verify"`: runs `entries` (warmEntries; each named with its kind,
 *   `npm` or `step`) with PATH, CARGO_TARGET_DIR, CARGO_INCREMENTAL=1 (the
 *   target/ is kept), SCCACHE_DIR and boat-rust-env.sh set, the `rust` and `other` groups side by side (the
 *   first group to fail stops the other; a group's result is written
 *   atomically), each step under `timeout`, and prints each entry's result
 *   as `=== MERGE_TRAIN_STEP <id> exit <code> <secs>s` (or `skipped`,
 *   `cancelled`) and the tail of its output, in plan order.
 * Exit: 0 only when every planned entry exited 0; 1 otherwise; 97 the
 * sandbox could not be synced.
 */
export function boatWarmScript({ mode = "verify", bundle = "batch.bundle", ref, root = WARM_ROOT, entries = [], env = {}, stepTimeoutS = 3600, passTailLines = 40, failTailLines = 400 }) {
  const L = [];
  L.push("#!/usr/bin/env bash", "# Written by pill-merge-train (--verify-mode boat-warm); run as `bash <job dir>/run.sh`.", "set -u", 'here="$(cd "$(dirname "$0")" && pwd)"');
  L.push('for old in "$(dirname "$here")"/mt-job-*; do [ -d "$old" ] && [ "$old" != "$here" ] && rm -rf "$old"; done');
  L.push(`ROOT=\${PILL_MERGE_TRAIN_WARM_ROOT:-${shq(root)}}`, 'logs="$here/merge-train-logs"', 'rm -rf "$logs"; mkdir -p "$logs"');
  L.push('infra() { echo "MERGE_TRAIN_INFRA $*"; exit 97; }');
  L.push(
    'if ! mkdir -p "$ROOT/train" "$ROOT/sccache" 2>/dev/null; then',
    '  if ! { sudo -n mkdir -p "$ROOT/train" "$ROOT/sccache" && sudo -n chown -R "$(id -u):$(id -g)" "$ROOT"; } 2>/dev/null; then',
    '    ROOT="$HOME/merge-train-warm"; mkdir -p "$ROOT/train" "$ROOT/sccache" || infra "cannot make $ROOT/train"',
    "  fi",
    "fi",
  );
  // The root it settled on (the `$HOME/merge-train-warm` fallback included), so the runner logs where it really is.
  L.push('echo "MERGE_TRAIN_ROOT $ROOT"');
  L.push('TRAIN="$ROOT/train"', 'cd "$TRAIN" || infra "cannot enter $TRAIN"');
  L.push("[ -d .git ] || git init -q . || infra 'git init failed'");
  L.push(`git -c advice.detachedHead=false fetch -q --no-tags "$here/${bundle}" ${shq(`+${ref}:refs/train/tip`)} || infra 'the bundle did not apply here (its base snapshot is missing)'`);
  L.push("git -c advice.detachedHead=false checkout -q --force --detach refs/train/tip || infra 'checkout failed'");
  L.push("git clean -fdq -e node_modules -e /target >/dev/null 2>&1 || true");
  L.push('echo "MERGE_TRAIN_SYNCED $(git rev-parse refs/train/tip)"');
  L.push('export PATH="$HOME/.local/bin:$PATH" CARGO_TARGET_DIR="$TRAIN/target" SCCACHE_DIR="$ROOT/sccache" CI=1');
  if (mode === "bootstrap") {
    L.push("if [ -f pill/scripts/boat-rust-tools.sh ]; then bash pill/scripts/boat-rust-tools.sh || infra 'boat-rust-tools.sh failed'; fi");
    L.push('echo "MERGE_TRAIN_READY"', "exit 0");
    return `${L.join("\n")}\n`;
  }
  for (const [k, v] of Object.entries(env)) if (v !== undefined && v !== null) L.push(`export ${k}=${shq(v)}`);
  L.push('[ -n "${PILL_MERGE_TRAIN_FILES_NAME:-}" ] && export PILL_MERGE_TRAIN_FILES_FILE="$here/$PILL_MERGE_TRAIN_FILES_NAME"');
  // This target/ is kept from batch to batch, so the workspace's own crates are built incrementally: boat-rust-env.sh
  // would turn that off, for sandboxes thrown away after one build. (It still does when the shared sccache is on.)
  L.push("export CARGO_INCREMENTAL=1");
  // What that costs is disk: let go of before boat-rust-env.sh stops a build (5 GiB), which would blame the branch.
  L.push(
    `free_gib() { df -Pk "$TRAIN" 2>/dev/null | awk 'NR == 2 { print int($4 / 1048576) }'; }`,
    `if [ -d target ] && [ "$(free_gib)" -lt ${WARM_DISK_LOW_GIB} ] 2>/dev/null; then echo "low disk: dropping incremental folders"; rm -rf target/*/incremental target/*/*/incremental; fi`,
    `if [ -d target ] && [ "$(free_gib)" -lt ${WARM_DISK_LEAST_GIB} ] 2>/dev/null; then echo "low disk: dropping target/"; rm -rf target; fi`,
  );
  L.push("if [ -f pill/scripts/boat-rust-env.sh ]; then . pill/scripts/boat-rust-env.sh; fi");
  L.push(`if command -v timeout >/dev/null 2>&1; then TO="timeout --kill-after=30 ${Math.max(1, Math.round(stepTimeoutS))}"; else TO=""; fi`);
  // One entry, by its kind (never by which files happen to be there): output to logs/<id>.log, `<exit> <secs>` to
  // logs/<id>.code; the running process in logs/<group>.pid.
  L.push(
    "run_entry() {",
    '  id=$1; group=$2; dir=$3; kind=$4; start=$(date +%s)',
    '  case "$kind" in npm) script="$here/npm-$id.sh" ;; step) script="$here/step-$id.sh" ;; *) echo "unknown entry kind $kind" >"$logs/$id.log"; echo "2 0" >"$logs/$id.code"; return 2 ;; esac',
    '  ( cd "$TRAIN/$dir" && exec $TO sh "$script" ) >"$logs/$id.log" 2>&1 &',
    '  echo $! >"$logs/$group.pid"; wait $!; c=$?',
    '  echo "$c $(( $(date +%s) - start ))" >"$logs/$id.code"',
    "  return $c",
    "}",
  );
  const groups = [...new Set(entries.map((e) => e.group))];
  for (const g of groups) {
    L.push(`group_${g}() {`);
    for (const e of entries.filter((x) => x.group === g)) L.push(`  run_entry ${e.id} ${g} ${shq(e.cwd)} ${e.kind === "npm" ? "npm" : "step"} || return 1`);
    L.push("  return 0", "}");
  }
  L.push("set -m");
  // A group's result is written whole (temp file, then rename): a poll never reads half of it.
  for (const g of groups) L.push(`( group_${g}; rc=$?; printf '%s\\n' "$rc" >"$logs/${g}.rc.tmp" && mv -f "$logs/${g}.rc.tmp" "$logs/${g}.rc" ) & pid_${g}=$!`);
  if (groups.length === 2) {
    const [a, b] = groups;
    const stop = (g) => `touch "$logs/${g}.cancelled"; kill -TERM -- -$pid_${g} 2>/dev/null; [ -f "$logs/${g}.pid" ] && kill -TERM "$(cat "$logs/${g}.pid")" 2>/dev/null`;
    const red = (g) => `[ -f "$logs/${g}.rc" ] && [ "$(cat "$logs/${g}.rc")" != 0 ]`;
    L.push(
      "while :; do",
      `  if ${red(a)} && [ ! -f "$logs/${b}.rc" ]; then ${stop(b)}; break; fi`,
      `  if ${red(b)} && [ ! -f "$logs/${a}.rc" ]; then ${stop(a)}; break; fi`,
      `  if [ -f "$logs/${a}.rc" ] && [ -f "$logs/${b}.rc" ]; then break; fi`,
      "  sleep 1",
      "done",
    );
  }
  // Fails closed: any planned entry that did not exit 0 (red, cancelled, skipped) makes the job red.
  L.push("wait", "set +m", "red=0");
  for (const e of entries) {
    L.push(
      `if [ -f "$logs/${e.id}.code" ]; then read c t <"$logs/${e.id}.code";`,
      `  if [ "$c" != 0 ] && [ -f "$logs/${e.group}.cancelled" ]; then echo "=== MERGE_TRAIN_STEP ${e.id} cancelled"; else echo "=== MERGE_TRAIN_STEP ${e.id} exit $c \${t}s"; fi`,
      `  if [ "$c" = 0 ]; then tail -n ${passTailLines} "$logs/${e.id}.log"; else tail -n ${failTailLines} "$logs/${e.id}.log"; red=1; fi`,
      // Started (a log) but stopped with its group before it could say how it ended: cancelled, never blamed.
      `elif [ -f "$logs/${e.id}.log" ] && [ -f "$logs/${e.group}.cancelled" ]; then echo "=== MERGE_TRAIN_STEP ${e.id} cancelled"; tail -n ${passTailLines} "$logs/${e.id}.log"; red=1;`,
      `else echo "=== MERGE_TRAIN_STEP ${e.id} skipped"; red=1; fi`,
    );
  }
  L.push('echo "=== MERGE_TRAIN_END $red"', "exit $red");
  return `${L.join("\n")}\n`;
}

/** The `npm ci` a warm job runs for a JS package: skipped while node_modules is stamped with the lockfile's hash. */
export function warmNpmScript(forceCi, ciCmd = "npm ci --no-audit --no-fund") {
  return [
    "set -e",
    'h=no-lockfile; [ -f package-lock.json ] && h=$(sha256sum package-lock.json | cut -d" " -f1)',
    `if [ ${forceCi ? 1 : 0} = 0 ] && [ -f node_modules/${LOCKHASH_FILE} ] && [ "$(cat node_modules/${LOCKHASH_FILE})" = "$h" ]; then echo "node_modules stamped"; exit 0; fi`,
    "rm -rf node_modules",
    ciCmd,
    `mkdir -p node_modules && echo "$h" > node_modules/${LOCKHASH_FILE}`,
    "",
  ].join("\n");
}

/**
 * Writes one warm job into `stagingRoot/<job dir>` (warmJobDirName): its
 * bundle (copied from `bundleFile`), `files.txt`, one `npm-<id>.sh` or
 * `step-<id>.sh` per entry and `run.sh`. Returns { jobDir, name, command }:
 * the folder to upload is `stagingRoot`, the command `bash <name>/run.sh`.
 */
export function stageWarmJob({ stagingRoot, mode = "verify", bundleFile, bundle = mode === "bootstrap" ? "seed.bundle" : "batch.bundle", ref, root = WARM_ROOT, entries = [], env = {}, files = [], stepTimeoutS = 3600, npmCiCmd, name = warmJobDirName() }) {
  const jobDir = join(stagingRoot, name);
  mkdirSync(jobDir, { recursive: true });
  writeFileSync(join(jobDir, bundle), readFileSync(bundleFile));
  if (mode !== "bootstrap") {
    const joined = files.join("\n");
    writeFileSync(join(jobDir, "files.txt"), joined ? `${joined}\n` : "");
    for (const e of entries) {
      if (e.kind === "npm") writeFileSync(join(jobDir, `npm-${e.id}.sh`), warmNpmScript(e.forceCi, npmCiCmd));
      else writeFileSync(join(jobDir, `step-${e.id}.sh`), `${e.cmd}\n`);
    }
  }
  writeFileSync(join(jobDir, "run.sh"), boatWarmScript({ mode, bundle, ref, root, entries, env: mode === "bootstrap" ? {} : { ...env, PILL_MERGE_TRAIN_FILES_NAME: "files.txt" }, stepTimeoutS }));
  return { jobDir, name, command: `bash ${name}/run.sh` };
}

/**
 * Reads a warm job's output: { root, synced, end, infra, steps: Map(id -> { state: exit|skipped|cancelled, code, secs, tail }) }.
 * `root` is the warm root the script settled on (`MERGE_TRAIN_ROOT`).
 * `end` is null when the output stops before `MERGE_TRAIN_END` (the job died); `root`, `synced` and `infra` only count
 * before any step (a step's output never speaks for the script).
 */
export function parseWarmOutput(text) {
  const out = { root: null, synced: null, end: null, infra: null, steps: new Map() };
  let current = null;
  for (const line of String(text || "").split("\n")) {
    let m;
    if (!current && out.end === null && out.root === null && (m = /^MERGE_TRAIN_ROOT (\/.*?)\s*$/.exec(line))) out.root = m[1];
    else if (!current && out.end === null && (m = /^MERGE_TRAIN_SYNCED ([0-9a-f]{40,64})\s*$/.exec(line))) out.synced = m[1];
    else if (!current && out.end === null && (m = /^MERGE_TRAIN_INFRA (.*)$/.exec(line))) out.infra = m[1];
    else if ((m = /^=== MERGE_TRAIN_END (\d+)\s*$/.exec(line))) {
      out.end = Number(m[1]);
      current = null;
    } else if ((m = /^=== MERGE_TRAIN_STEP (\d+) (?:exit (\d+) (\d+)s|(skipped|cancelled))\s*$/.exec(line))) {
      current = { state: m[4] || "exit", code: m[2] !== undefined ? Number(m[2]) : null, secs: m[3] !== undefined ? Number(m[3]) : null, lines: [] };
      out.steps.set(Number(m[1]), current);
    } else if (current) current.lines.push(line);
  }
  for (const step of out.steps.values()) {
    step.tail = step.lines.join("\n").trimEnd();
    delete step.lines;
  }
  return out;
}

/**
 * Whether a job's failure is its sandbox's (gone, expired, destroyed), not
 * the code's: read from the hub's own words only (the job row's `log`, as
 * `hubLog`, and the call's `error`), never from what the command printed,
 * where a test may well be named `..._sandbox_gone_...`.
 */
export function sandboxGone(res) {
  // Only what the hub said (its `log`, the call's error): never the command's output, where a test may be named so.
  const text = `${res?.error || ""}\n${res?.hubLog || ""}`;
  return /sandbox[^\n]{0,120}?(gone|not found|no such|unknown|destroyed|expired|not running|is not kept|does not exist)/i.test(text) || /\b(bx_[A-Za-z0-9]+)\b[^\n]{0,80}?(gone|not found|destroyed|expired)/i.test(text);
}

/** The id of the sandbox a bootstrap job kept: the job row's `sandbox_id`, else `kept <id>` in what it said. */
function keptSandboxId(res) {
  if (res?.sandboxId) return res.sandboxId;
  const m = /\bkept (?:sandbox )?`?([A-Za-z0-9][A-Za-z0-9_.:-]{2,})`?/.exec(`${res?.error || ""}\n${res?.output || ""}`) || /\b(bx_[A-Za-z0-9]+)\b/.exec(`${res?.output || ""}`);
  return m ? m[1] : null;
}

/**
 * The boat-warm verifier: the same contract as makeVerifier
 * (`({ tip, base, files?, onlyStep? }) -> { ok, failed?, steps, logFile, tail?, code?, infra? }`),
 * with the checks run in one kept boat.dev sandbox per lane, reached only
 * through the hub (`board.runSandboxJob` / `board.destroySandbox`: `pill-hub
 * cmd job.start`, `pill-hub read record.rows | job.output | sandbox.destroy`),
 * never a sandbox CLI, and never with GitHub credentials in the sandbox.
 *
 * - The plan is made here, from the tip's tree (gitTreeFs).
 * - Bootstrap (no saved sandbox, or too little of its TTL left: under 30
 *   minutes, or a quarter of a shorter TTL): the old one is destroyed (best
 *   effort) and one job keeps a new one (`keep: true, ttl_s, size`, its
 *   `timeout_s` never above `ttl_s`), sent a bundle of a snapshot commit of
 *   the tip's tree (the hub's pack never sends `.git`): it checks it out at
 *   `<root>/train` and installs the Rust tools. Saved in
 *   `<state-dir>/warm-sandbox-<lane>.json` as { sandboxId, thread (whose
 *   jobs keep it), createdAt (taken before the bootstrap job starts), ttlS,
 *   syncedSha, syncedSnap }. A saved sandbox of another thread (or of none
 *   recorded) is left alone, never reused or destroyed: a new one is kept.
 * - Each check sends only its own job folder (stageWarmJob): `batch.bundle`
 *   (`git bundle create <syncedSnap>..` a new snapshot commit of the tip's
 *   tree on top of the last one the sandbox has: the trees' difference
 *   alone) and the generated scripts, staged under the OS temp folder; its
 *   `timeout_s` never runs past the sandbox's TTL.
 * - Rust and the rest run side by side (boatWarmScript).
 * - A sandbox gone or out of sync (the job ended without a result, or the
 *   bundle did not apply): its state is dropped and the check runs once more
 *   on a new sandbox; failing again, it is `infra`. A job that reached its
 *   result is judged by it alone: red is the code's.
 * `deps.runJob(args)` replaces `board.runSandboxJob` (tests); `deps.now` the clock.
 */
export function makeBoatWarmVerifier({ git, board, opts, log = () => {}, runJob = null, now = Date.now }) {
  const lane = opts.lane || "C";
  const stateDir = opts.stateDir || join(tmpdir(), "pill-merge-train-state");
  const stateFile = warmStateFile(stateDir, lane);
  const ref = warmRef(lane);
  const ttlS = clampTtl(opts.sandboxTtl ?? SANDBOX_TTL_MAX);
  // The life a sandbox must have left to take a check: 30 minutes, or a quarter of a shorter TTL.
  const refreshS = Math.min(SANDBOX_TTL_REFRESH_S, Math.floor(ttlS / 4));
  const size = opts.sandboxSize || "xlarge";
  const root = opts.sandboxRoot || WARM_ROOT;
  const jobTimeoutS = opts.sandboxJobTimeoutS ?? 3 * 3600;
  const stepTimeoutS = Math.round((opts.stepTimeoutMs ?? 60 * 60_000) / 1000);
  // The thread the jobs are its: PILL_THREAD (the runner's own), else the holder (a thread id on a live run).
  const thread = opts.jobThread || process.env.PILL_THREAD || opts.holder || null;
  const logDir = opts.logDir || tmpdir();
  const job = runJob || ((args) => board.runSandboxJob(args));
  let n = 0;
  let state = readWarmState(stateFile);
  // A sandbox some other thread kept (the runner started again under another PILL_THREAD or holder, or a state file
  // from before owners were saved) is never this one's to use or destroy: a job.start in it would be asked of a
  // person (not the caller's own kept sandbox), and sandbox.destroy refused. Forgotten here (never touched); it
  // ends with its own TTL; a fresh one is kept for this thread.
  if (state && (!state.thread || state.thread !== thread)) {
    log(`boat-warm: saved sandbox ${state.sandboxId} was kept by ${state.thread || "an unrecorded thread"}, not ${thread || "this runner"}; leaving it to its TTL and bootstrapping a new one`);
    state = null;
    rmSync(stateFile, { force: true });
  }

  const save = () => {
    mkdirSync(stateDir, { recursive: true });
    writeFileSync(stateFile, `${JSON.stringify(state, null, 2)}\n`);
  };
  const forget = (why) => {
    if (state?.sandboxId) {
      log(`boat-warm: dropping sandbox ${state.sandboxId} (${why})`);
      try {
        if (typeof board?.destroySandbox === "function") board.destroySandbox(state.sandboxId);
      } catch {}
    }
    state = null;
    rmSync(stateFile, { force: true });
  };
  const snapshot = (tip, parent) => {
    const message = `merge-train warm snapshot of ${tip}\n\nlane ${lane}${parent ? `, after ${parent}` : ""}, ${now()}\n`;
    const commit = commitTree(git, treeOf(git, tip), parent ? [parent] : [], message);
    git(["update-ref", ref, commit]);
    return commit;
  };
  // Never under --log-dir: inside a git checkout the hub's pack would send only what Git keeps.
  const staging = () => mkdtempSync(join(tmpdir(), "pill-merge-train-warm-"));
  const leftS = () => (state ? Math.floor((state.createdAt + state.ttlS * 1000 - now()) / 1000) : 0);

  const bootstrap = (tip) => {
    if (state) forget("rotating");
    const snap = snapshot(tip, null);
    const dir = staging();
    try {
      const bundleFile = join(dir, "seed.bundle.src");
      git(["bundle", "create", "--quiet", bundleFile, ref]);
      const staged = stageWarmJob({ stagingRoot: dir, mode: "bootstrap", bundleFile, ref, root });
      rmSync(bundleFile, { force: true });
      log(`boat-warm: bootstrapping a kept ${size} sandbox for lane ${lane} (ttl ${ttlS}s)`);
      // Its life starts with the job that makes it: stamped before, never after it ran.
      const createdAt = now();
      const res = job({
        thread,
        command: staged.command,
        sandbox: { keep: true, ttl_s: ttlS, size, folder: dir, reuse_verified: false, timeout_s: Math.min(jobTimeoutS, ttlS) },
        timeoutS: Math.min(jobTimeoutS, ttlS),
      });
      const said = parseWarmOutput(res?.output || "");
      const synced = said.synced;
      const sandboxId = keptSandboxId(res);
      if (!res?.ok || synced !== snap || !sandboxId) {
        if (sandboxId) {
          try {
            board?.destroySandbox?.(sandboxId);
          } catch {}
        }
        return { ok: false, why: `bootstrap failed: ${res?.error || parseWarmOutput(res?.output || "").infra || (sandboxId ? `exit ${res?.exitCode ?? "?"}` : "no kept sandbox id")}`, output: res?.output || "" };
      }
      state = { sandboxId, thread, createdAt, ttlS, syncedSha: tip, syncedSnap: snap };
      save();
      // Where the script really made it: the configured root, or its $HOME fallback.
      log(`boat-warm: sandbox ${sandboxId} ready at ${said.root || root}/train`);
      return { ok: true };
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  };

  /** Whether the saved sandbox may take this check: it has life left and the snapshot chain is still here. */
  const fresh = () => {
    if (!state) return false;
    const left = leftS();
    if (left < refreshS) {
      log(`boat-warm: sandbox ${state.sandboxId} has ${Math.max(0, left)}s left; rotating`);
      return false;
    }
    if (!state.syncedSnap || !revParse(git, state.syncedSnap)) {
      log(`boat-warm: snapshot ${String(state.syncedSnap).slice(0, 10)} is not here; bootstrapping again`);
      return false;
    }
    return true;
  };

  const once = ({ tip, steps, env, files, logFile }) => {
    if (!fresh()) {
      const b = bootstrap(tip);
      if (!b.ok) return { retry: true, why: b.why, output: b.output };
    }
    const entries = warmEntries(steps);
    const snap = snapshot(tip, state.syncedSnap);
    const dir = staging();
    try {
      const bundleFile = join(dir, "batch.bundle.src");
      git(["bundle", "create", "--quiet", bundleFile, `${state.syncedSnap}..${ref}`]);
      const staged = stageWarmJob({ stagingRoot: dir, bundleFile, ref, root, entries, env, files, stepTimeoutS, npmCiCmd: opts.npmCiCmd });
      rmSync(bundleFile, { force: true });
      // Never past the sandbox's own end.
      const timeoutS = Math.min(jobTimeoutS, Math.max(60, leftS()));
      const res = job({
        thread,
        command: staged.command,
        sandbox: { sandbox: state.sandboxId, folder: dir, reuse_verified: false, timeout_s: timeoutS },
        timeoutS,
      });
      const parsed = parseWarmOutput(res?.output || "");
      if (parsed.synced === snap) {
        state.syncedSnap = snap;
        state.syncedSha = tip;
        save();
      }
      writeFileSync(logFile, `# boat-warm ${state.sandboxId} job ${res?.jobId || "?"} (${res?.state || "?"}, exit ${res?.exitCode ?? "?"})\n${res?.output || ""}${res?.error ? `\n${res.error}\n` : ""}`);
      // A job that reached its result (MERGE_TRAIN_END) is judged by it: a red there is the code's, whatever it printed.
      if (parsed.end !== null && res?.exitCode !== 97) return { res, parsed, entries };
      // Out of sync (the bundle did not apply), or ended without a result (the sandbox went, the job was killed).
      const why =
        res?.exitCode === 97 || parsed.infra
          ? `sandbox ${state.sandboxId} is out of sync: ${parsed.infra || "exit 97"}`
          : sandboxGone(res)
            ? `sandbox ${state.sandboxId} is gone`
            : res?.error || `job ended ${res?.state || "?"} without a result`;
      return { retry: true, why, output: res?.output || "" };
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  };

  const verify = ({ tip, base, files: given = null, onlyStep = null, docOnly: givenDocs = null }) => {
    const files = given ?? changedFiles(git, base, tip);
    const docOnly = givenDocs ?? docOnlyRust(git, base, tip, files);
    let steps = opts.verifyCmd ? [{ name: "verify-cmd", cwd: ".", cmd: opts.verifyCmd, keys: ["verify-cmd"] }] : planVerification(files, gitTreeFs(git, tip), { lane, docOnly });
    if (onlyStep) {
      const only = pickSteps(steps, onlyStep);
      if (only.length) steps = only;
    }
    const name = `verify-${String(++n).padStart(2, "0")}-${tip.slice(0, 10)}`;
    mkdirSync(logDir, { recursive: true });
    const logFile = join(logDir, `${name}.log`);
    if (steps.length === 0) {
      writeFileSync(logFile, `# verify ${base.slice(0, 10)}..${tip.slice(0, 10)}: nothing to check for these paths\n`);
      return { ok: true, steps: [], logFile };
    }
    const joined = files.join("\n");
    const env = {
      PILL_MERGE_TRAIN_BASE: base,
      PILL_MERGE_TRAIN_TIP: tip,
      PILL_MERGE_TRAIN_LANE: lane,
      ...(Buffer.byteLength(joined, "utf8") <= INLINE_FILES_MAX ? { PILL_MERGE_TRAIN_FILES: joined } : {}),
    };
    log(`verify (boat-warm): ${steps.map((s) => s.name).join("; ")}`);
    let got = once({ tip, steps, env, files, logFile });
    if (got.retry) {
      forget(got.why);
      log(`boat-warm: ${got.why}; once more on a new sandbox`);
      got = once({ tip, steps, env, files, logFile });
      if (got.retry) {
        forget(got.why);
        if (!existsSync(logFile)) writeFileSync(logFile, `# boat-warm: ${got.why}\n${got.output || ""}`);
        return { ok: false, failed: "boat-warm: sandbox", steps, logFile, tail: tail(`${got.output || ""}\n${got.why}`), code: null, infra: true };
      }
    }
    const { res, parsed, entries } = got;
    // Green only when the job says so and every planned entry is there, exit 0: anything less fails closed.
    const allPassed = entries.every((e) => {
      const r = parsed.steps.get(e.id);
      return r && r.state === "exit" && r.code === 0;
    });
    if (res.exitCode === 0 && parsed.end === 0 && allPassed) return { ok: true, steps, logFile };
    const bad = entries.find((e) => {
      const r = parsed.steps.get(e.id);
      return r && r.state === "exit" && r.code !== 0;
    });
    if (!bad) {
      // Red with no step to blame (a result cut short, a step never run): the machine's, never a green.
      return { ok: false, failed: "boat-warm: job", steps, logFile, tail: tail(`${res.output || ""}${res.error ? `\n${res.error}` : ""}`), code: res.exitCode, infra: true };
    }
    const r = parsed.steps.get(bad.id);
    // `timeout` says 124 (137 after its kill), a signal >= 128: the machine's failure, as the local verifier reads it.
    return { ok: false, failed: bad.name, steps, docOnly, logFile, tail: tail(r.tail || ""), code: r.code, timedOut: r.code === 124, infra: r.code === 124 || r.code >= 128 };
  };
  verify.state = () => (state ? { ...state } : null);
  verify.stateFile = stateFile;
  return verify;
}

/** The tail of a failed command's output, with the spawn error (E2BIG, ENOENT...) when there is one. */
export function failureTail(res) {
  const error = res.error ? String(res.error.message || res.error) : "";
  return tail(`${res.stdout || ""}${res.stderr || ""}${error ? `\n${error}` : ""}`);
}

function tail(text, lines = LOG_TAIL_LINES) {
  return text.trimEnd().split("\n").slice(-lines).join("\n");
}

// ---------------------------------------------------------------------------
// Board

/** `--push-mode`: how main is pushed. */
export const PUSH_MODES = Object.freeze(["auto", "hub", "git"]);

/** The hub pushes to the checkout's `origin` and nowhere else. */
const HUB_PUSHES_ORIGIN = "--push-mode hub pushes to origin alone: leave out --remote, or use --push-mode git";

/**
 * Whether main is pushed by the hub: `--push-mode hub`, or `auto` on a board
 * that reaches the hub's branch tools, when `remote` is `origin`.
 */
export function pushesThroughHub(mode, board, remote = "origin") {
  if (mode === "git") return false;
  return mode === "hub" || (!!board?.hubGit && remote === "origin");
}

/** How long a branch tool may take: past the 630 s the node waits for the hub (`GIT_HANDOFF_WAIT` and its grace). */
const HUB_GIT_TIMEOUT_MS = 12 * 60_000;
/**
 * The hub's words for a fetch it will refuse again until the author publishes
 * or labels the root anew: no such handoff, labels that name none, or a base
 * neither on origin (just fetched) nor in a live handoff, or stacked past
 * what the hub joins. Anything else may pass, a search for that base that
 * only ran out of time too.
 */
const HANDOFF_GONE = new RegExp(
  [
    // git_handoff.rs: resolve, fetch_with
    "\\bno handoff (?:gho_|of |at )",
    "bundle is gone from the hub",
    "bundle on the hub no longer matches",
    "names more than one handoff",
    "name a handoff: `handoff`",
    // proto's wire.rs: check_commit_prefix, check_git_ref_name
    "is not a commit id: give 7 to 40 hex",
    "is not a branch name Pill hands to Git",
    // git_handoff.rs: unstacked; the git-handoff crate: build_bridge_for
    "the handoff's (?:base|prerequisite) [0-9a-f]+ is not on origin",
    // git_handoff.rs: past_stack
    "the handoff's base is not on origin, and (?!.*took longer than)",
  ].join("|"),
);
/** The hub's words for a push this thread may never make (`PUSH_REFUSED`, `WIP_ONLY`, a capped Hive): trying again is no use. */
const PUSH_NOT_ALLOWED = /may push no branch|pushes wip\/<slug>|capped (?:to wip|as a worker)|only the Hive|in an isolated VM/;

/** `--transport`: how CliBoard reaches the hub. */
export const TRANSPORTS = Object.freeze(["auto", "cli", "mcp"]);

/**
 * How the board is reached (`--transport`): `cli` (`pill-hub`, on the hub's
 * own box: PILL_HUB_BIN / PILL_HUB_DATA) or `mcp` (the thread's own tool
 * server, as a thread on a remote node or in a cloud sandbox has it:
 * PILL_TOOLS_AT + PILL_TOOLS_KEY). `auto` takes `mcp` when both of those are
 * set and neither PILL_HUB_BIN nor PILL_HUB_DATA is (nor a `pill-hub` binary
 * is named), else `cli`.
 */
export function pickTransport(asked = "auto", env = process.env, { bin = null } = {}) {
  const want = String(asked || "auto").toLowerCase();
  if (want === "cli" || want === "mcp") return want;
  const set = (k) => typeof env?.[k] === "string" && env[k].trim() !== "";
  if (bin || set("PILL_HUB_BIN") || set("PILL_HUB_DATA")) return "cli";
  return set("PILL_TOOLS_AT") && set("PILL_TOOLS_KEY") ? "mcp" : "cli";
}

/** The options hubCallOf maps for each `board` verb, as the hub's CLI reads them (board_cli.rs `read_args`, `label`, `reply`). */
const HUB_CALL_OPTIONS = Object.freeze({
  read: { valued: ["label", "fields", "limit", "before", "after", "re", "view", "by", "text", "mentions", "project"], switches: ["json", "all", "notices"] },
  label: { valued: ["set", "unset", "if", "if-unset", "project"], switches: ["json"] },
  reply: { valued: ["label", "after", "to", "project"], switches: ["json"] },
});

/**
 * The hub call a `pill-hub` command line of CliBoard's makes, as the hub's
 * own CLI makes it (`crates/hub/src/board_cli.rs`, `main.rs`):
 * { do: "command" | "read" | "tool", name, args }. `cmd <name> <json>` and
 * `read <name> <json>` as they are, and `tool <name> <json>`, a thread's tool
 * the CLI has no word for; `board read <channel|seq|*>` (`--label`,
 * `--fields`, `--limit`, `--before`, `--after`, `--re`, `--view`, `--by`,
 * `--text`, `--mentions`, `--notices`), `board label <seq>` (`--set`,
 * `--unset`, `--if`, `--if-unset`) and `board reply <seq> <body>` (`--label`,
 * `--after`, `--to`), each with `--project` when given; an option given twice
 * counts by its last value, as the CLI's. Throws for anything else: another
 * verb, an option it does not map, an option with no value.
 */
export function hubCallOf(words) {
  const [verb, ...rest] = words;
  if (verb === "tool") return { do: "tool", name: rest[0], args: JSON.parse(rest[1] ?? "{}") };
  if (verb === "cmd" || verb === "read") return { do: verb === "cmd" ? "command" : "read", name: rest[0], args: JSON.parse(rest[1] ?? "{}") };
  if (verb !== "board") throw new Error(`pill-hub ${verb}: no hub call for it`);
  const sub = rest[0];
  const allowed = HUB_CALL_OPTIONS[sub];
  if (!allowed) throw new Error(`pill-hub board ${sub}: no hub call for it`);
  // The fixed words first (a reply's body may look like an option), then the options: only those this verb
  // maps (never one dropped in silence, which would widen a read over mcp that cli narrows).
  const fixed = sub === "reply" ? 3 : 2;
  const opts = new Map();
  const on = new Set();
  for (let i = fixed; i < rest.length; i++) {
    const word = rest[i];
    if (!word.startsWith("--")) throw new Error(`pill-hub board ${sub}: unexpected word ${word}`);
    const key = word.slice(2);
    if (allowed.switches.includes(key)) on.add(key);
    else if (allowed.valued.includes(key)) {
      if (i + 1 >= rest.length) throw new Error(`pill-hub board ${sub}: --${key} needs a value`);
      if (!opts.has(key)) opts.set(key, []);
      opts.get(key).push(rest[++i]);
    } else throw new Error(`pill-hub board ${sub}: --${key} is not an option hubCallOf maps`);
  }
  // Given twice, the last one counts, as the hub's CLI reads it (board_cli.rs `Line::one`).
  const one = (k) => opts.get(k)?.at(-1);
  const all = (k) => opts.get(k) || [];
  const seqOf = (w) => {
    const n = Number(String(w ?? "").replace(/^#/, ""));
    if (!Number.isInteger(n) || n < 0) throw new Error(`pill-hub board ${sub}: ${w} is not a #seq`);
    return n;
  };
  const labelsOf = (pairs) => {
    const out = {};
    for (const pair of pairs) {
      const at = pair.indexOf("=");
      if (at < 0) throw new Error(`\`${pair}\` is not key=value`);
      out[pair.slice(0, at).trim()] = pair.slice(at + 1).trim();
    }
    return out;
  };
  let name;
  let args;
  if (sub === "read") {
    name = "board.read";
    args = {};
    const at = rest[1];
    if (on.has("all") || at === undefined || at === "*") args.all = true;
    else if (/^#?\d+$/.test(at)) args.thread = seqOf(at);
    else args.channel = at;
    for (const k of ["after", "before", "limit", "re"]) if (one(k) !== undefined) args[k] = seqOf(one(k));
    if (all("by").length) args.by = all("by");
    if (all("label").length) args.labels = all("label");
    for (const k of ["text", "mentions"]) if (one(k) !== undefined) args[k] = one(k);
    if (on.has("notices")) args.notices = true;
    if (one("view") !== undefined) args.view = one("view");
    const fields = all("fields").flatMap((f) => f.split(",")).map((f) => f.trim()).filter(Boolean);
    if (fields.length) args.fields = fields;
  } else if (sub === "label") {
    name = "board.label";
    args = { seq: seqOf(rest[1]), set: labelsOf(all("set")), unset: all("unset"), if_unset: all("if-unset"), if: labelsOf(all("if")) };
  } else if (sub === "reply") {
    name = "board.reply";
    args = { thread: seqOf(rest[1]), body: rest[2] ?? "", labels: labelsOf(all("label")) };
    if (one("after") !== undefined) args.after = seqOf(one("after"));
    if (one("to") !== undefined) args.reply_to = seqOf(one("to"));
  }
  if (one("project") !== undefined) args.project = one("project");
  return { do: name === "board.read" ? "read" : "command", name, args };
}

/**
 * The MCP client a CliBoard in `mcp` transport runs for each call: a Node
 * child of its own (`node -e`), so the board stays synchronous. The call
 * comes on stdin ({ tool, arguments, timeoutMs }); the thread's tool server
 * and key come from the child's environment alone (PILL_TOOLS_AT,
 * PILL_TOOLS_KEY), never its arguments, where `ps` would show the key. It
 * speaks the tool protocol a JSON-RPC message a line, as `pill-tool` does
 * (`crates/shim/src/tool.rs`, `crates/node/src/tools.rs`): the key line,
 * `initialize`, `notifications/initialized`, then `tools/call`. Only a tool
 * the server does not know by its own name (JSON-RPC -32601 or "unknown
 * tool", or the node's "this thread has no tool named") is called once more
 * through `tool_run`; anything the hub answered, a refusal included, is the
 * answer, never retried. One JSON line out: { ok, text, isError, via } or
 * { ok: false, error }.
 */
export const MCP_CALL_HELPER = String.raw`
"use strict";
const net = require("node:net");
const fs = require("node:fs");
const done = (v) => {
  fs.writeSync(1, JSON.stringify(v) + "\n");
  process.exit(0);
};
let req;
try {
  req = JSON.parse(fs.readFileSync(0, "utf8"));
} catch (err) {
  done({ ok: false, error: "no call on stdin: " + err.message });
}
const at = String(process.env.PILL_TOOLS_AT || "").trim();
const key = String(process.env.PILL_TOOLS_KEY || "");
if (!at || !key) done({ ok: false, error: "PILL_TOOLS_AT and PILL_TOOLS_KEY are not set: run it where a thread's harness runs" });
const m = /^(?:[a-z]+:\/\/)?(\[[^\]]+\]|[^:/\s]+):(\d+)/i.exec(at);
if (!m) done({ ok: false, error: "PILL_TOOLS_AT is not host:port" });
const host = m[1].replace(/^\[|\]$/g, "");
setTimeout(() => done({ ok: false, error: "the tool server at " + at + " did not answer in " + (req.timeoutMs || 60000) + "ms" }), req.timeoutMs || 60000);
const sock = net.connect({ host, port: Number(m[2]) });
sock.setNoDelay(true);
sock.setEncoding("utf8");
const waiting = new Map();
let buf = "";
let next = 1;
const send = (msg) => sock.write(JSON.stringify(msg) + "\n");
const request = (method, params) =>
  new Promise((resolve) => {
    const id = next++;
    waiting.set(id, resolve);
    send({ jsonrpc: "2.0", id, method, params });
  });
sock.on("data", (chunk) => {
  buf += chunk;
  let i;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i).trim();
    buf = buf.slice(i + 1);
    if (!line) continue;
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      continue;
    }
    const w = msg && msg.id !== undefined && msg.id !== null ? waiting.get(msg.id) : null;
    if (w) {
      waiting.delete(msg.id);
      w(msg);
    }
  }
});
sock.on("error", (err) => done({ ok: false, error: "the tool server at " + at + ": " + err.message }));
sock.on("close", () => done({ ok: false, error: "the tool server closed the line" }));
const textOf = (result) => (Array.isArray(result && result.content) ? result.content.filter((c) => c && typeof c.text === "string").map((c) => c.text).join("\n") : "");
const unknownTool = (msg) => !!msg.error && (msg.error.code === -32601 || /unknown tool/i.test(String(msg.error.message || "")));
const notListed = (msg) => !!(msg.result && msg.result.isError) && /^this thread has no tool named /.test(textOf(msg.result));
sock.on("connect", async () => {
  send({ key });
  const init = await request("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "pill-merge-train", version: "1" } });
  if (init.error) done({ ok: false, error: "initialize: " + (init.error.message || JSON.stringify(init.error)) });
  send({ jsonrpc: "2.0", method: "notifications/initialized" });
  let via = "direct";
  let msg = await request("tools/call", { name: req.tool, arguments: req.arguments || {} });
  if (unknownTool(msg) || notListed(msg)) {
    via = "tool_run";
    msg = await request("tools/call", { name: "tool_run", arguments: { name: req.tool, args: req.arguments || {} } });
  }
  // Through tool_run, a failure still names the tool asked for (a flat surface says only "no tool named tool_run").
  const named = (said) => (via === "tool_run" ? req.tool + " (not known by its name; through tool_run): " + said : said);
  if (msg.error) done({ ok: false, error: named(String(msg.error.message || "the call failed")), via });
  const isError = !!(msg.result && msg.result.isError);
  done({ ok: true, text: isError ? named(textOf(msg.result)) : textOf(msg.result), isError, via });
});
`;

/**
 * The board through `pill-hub board ... --json` / `pill-hub cmd` / `pill-hub
 * read` (transport `cli`), or the same calls as the thread's own MCP tools
 * (transport `mcp`: MCP_CALL_HELPER, the hub's names with `_` for `.`, the
 * same arguments; see pickTransport). Every method builds the `pill-hub`
 * words; in `mcp` they are made into the hub call they stand for
 * (hubCallOf), so both transports send the hub the same thing.
 *
 * Over `mcp`, the node passes a thread's calls on only while its turn runs
 * or its harness holds model work: a runner left looping after its thread's
 * turn ended is refused (and says so) until the next turn.
 */
export class CliBoard {
  constructor({ bin = null, token = process.env.PILL_THREAD_TOKEN, project = process.env.PILL_PROJECT, sleep = sleepSync, now = Date.now, transport = "auto", env = process.env, spawn = run, mcpTimeoutMs = 60_000 } = {}) {
    if (!TRANSPORTS.includes(String(transport || "auto").toLowerCase())) throw new UsageError("--transport must be auto, cli or mcp");
    this.transport = pickTransport(transport, env, { bin });
    this.bin = bin || env?.PILL_HUB_BIN || "pill-hub";
    this.token = token;
    this.project = project;
    this.sleep = sleep;
    this.now = now;
    this.env = env;
    this.spawn = spawn;
    this.mcpTimeoutMs = mcpTimeoutMs;
    if (this.transport === "mcp" && !(env?.PILL_TOOLS_AT && env?.PILL_TOOLS_KEY)) throw new UsageError("--transport mcp needs PILL_TOOLS_AT and PILL_TOOLS_KEY (a thread's own tool server)");
  }
  /** One hub call over the thread's tool server: the answer as `pill-hub` gives it ({ ok, result } or { ok: false, error }). */
  #mcp(words, timeoutMs = this.mcpTimeoutMs) {
    let call;
    try {
      call = hubCallOf(words);
    } catch (err) {
      return { ok: false, error: err.message };
    }
    const tool = call.name.replace(/\./g, "_");
    // The key stays in the child's environment: its arguments are the helper's code alone.
    const res = this.spawn(process.execPath, ["-e", MCP_CALL_HELPER], {
      input: JSON.stringify({ tool, arguments: call.args, timeoutMs: timeoutMs - 5_000 }),
      env: this.env,
      replaceEnv: true,
      timeoutMs,
    });
    let got = null;
    try {
      got = JSON.parse(String(res.stdout || "").trim().split("\n").filter(Boolean).pop() || "null");
    } catch {}
    if (!got) return { ok: false, error: (res.stderr || res.stdout || String(res.error || "no answer from the tool server")).trim() };
    if (!got.ok) return { ok: false, error: got.error || "the call failed" };
    if (got.isError) return { ok: false, error: got.text || `${tool} was refused` };
    let result = got.text;
    try {
      result = JSON.parse(got.text);
    } catch {}
    return { ok: true, result };
  }
  #call(args) {
    if (this.transport === "mcp") return this.#mcp(args);
    const extra = [];
    if (this.token) extra.push("--as-thread", this.token);
    const res = run(this.bin, [...args, ...extra], { timeoutMs: 60_000 });
    let answer = null;
    try {
      answer = JSON.parse(res.stdout.trim().split("\n").filter(Boolean).pop() || "null");
    } catch {}
    if (!answer) return { ok: false, error: (res.stderr || res.stdout || String(res.error || "no answer")).trim() };
    return answer;
  }
  /** Whether the hub's branch tools are reached: a thread's tool server has them, `pill-hub` does not. */
  get hubGit() {
    return this.transport === "mcp";
  }
  /** One of the hub's branch tools: { ok: true, result } or { ok: false, error }. */
  #git(tool, args) {
    if (!this.hubGit) return { ok: false, error: `${tool} is a thread's tool, which pill-hub does not have: run with --transport mcp` };
    const answer = this.#mcp(["tool", tool, JSON.stringify(args)], HUB_GIT_TIMEOUT_MS);
    if (answer.ok !== true) return { ok: false, error: errorText(answer) };
    return answer.result && typeof answer.result === "object" ? { ok: true, result: answer.result } : { ok: false, error: `${tool} gave no answer to read: ${String(answer.result).slice(0, 300)}` };
  }
  /**
   * Fetches a published handoff (by its id, else by `branch` and `commit`)
   * onto `ref` of the repository at `folder`: { ok: true, commit } or
   * { ok: false, error, gone }, `gone` when asking again is no use (HANDOFF_GONE).
   */
  fetchHandoff({ handoff = null, branch = null, commit = null, folder, ref }) {
    const named = handoff ? { handoff } : { ...(branch ? { branch } : {}), ...(commit ? { commit } : {}) };
    const got = this.#git("branch_fetch", { ...named, folder, ref_name: ref });
    return got.ok ? { ok: true, commit: got.result.commit } : { ok: false, error: got.error, gone: HANDOFF_GONE.test(got.error) };
  }
  /** Fetches `branch` of origin with the hub's key onto refs/remotes/origin/<branch>: { ok, commit?, error? }. */
  fetchOrigin({ branch, folder }) {
    const got = this.#git("git_fetch", { branch, folder });
    return got.ok ? { ok: true, commit: got.result.commit } : got;
  }
  /**
   * Has the hub push `commit`, the tip of the local branch `branch` built on
   * `base`, to origin's `to`, as a fast-forward: published (branch_publish),
   * then pushed (branch_push). { ok: true, handoff } or { ok: false, error,
   * final }, `final` when this thread may never push there.
   */
  pushThroughHub({ folder, branch, base, commit, to, note }) {
    const made = this.#git("branch_publish", { folder, branch, base, item: null, note });
    if (!made.ok) return { ok: false, error: `branch_publish: ${made.error}`, final: PUSH_NOT_ALLOWED.test(made.error) };
    const { handoff, commit: at } = made.result;
    if (!handoff || at !== commit) return { ok: false, error: `branch_publish gave ${handoff || "no handoff"} at ${at || "no commit"}, not ${commit}`, final: false };
    const sent = this.#git("branch_push", { handoff, remote_branch: to });
    if (!sent.ok) return { ok: false, error: `branch_push ${handoff}: ${sent.error}`, final: PUSH_NOT_ALLOWED.test(sent.error) };
    if (sent.result.new !== commit) return { ok: false, error: `branch_push ${handoff} left ${to} at ${sent.result.new || "no commit"}, not ${commit}`, final: false };
    return { ok: true, handoff };
  }
  #board(args) {
    const withProject = this.project ? [...args, "--project", this.project] : args;
    return this.#call(["board", ...withProject, "--json"]);
  }
  /**
   * Every root of `waves/merges` with these labels, oldest included: only
   * `seq` and `labels` are asked for (a thread's page is held to about 4 KB),
   * and pages are read until the board says there are no more.
   */
  #readQueue(labels) {
    const out = [];
    let before = null;
    for (let page = 0; page < 500; page++) {
      const args = ["read", "waves/merges", ...labels.flatMap((l) => ["--label", l]), "--fields", "seq,labels", "--limit", "500"];
      if (before !== null) args.push("--before", String(before));
      const answer = this.#board(args);
      if (answer.ok === false) throw new Error(`board read waves/merges: ${errorText(answer)}`);
      out.push(...messagesOf(answer));
      const result = answer.result || answer;
      const next = Number(result.next_before);
      if (!result.more) return out;
      if (!Number.isFinite(next) || (before !== null && next >= before)) throw new Error(`board read waves/merges: paging did not move back from #${before ?? "head"}`);
      before = next;
    }
    throw new Error("board read waves/merges: more than 500 pages");
  }
  readAllReady() {
    return this.#readQueue(["status=ready"]);
  }
  readReady(lane) {
    return this.#readQueue(["status=ready", `lane=${lane}`]);
  }
  readMerging(lane) {
    return this.#readQueue(["status=merging", `lane=${lane}`]);
  }
  readMessage(seq) {
    const answer = this.#board(["read", String(seq), "--view", "full", "--limit", "1"]);
    if (answer.ok === false) throw new Error(`board read #${seq}: ${errorText(answer)}`);
    return messagesOf(answer).find((m) => m.seq === seq) || null;
  }
  label(seq, { if: cond = {}, ifUnset = [], set = {}, unset = [] }) {
    const args = ["label", String(seq)];
    for (const [k, v] of Object.entries(set)) args.push("--set", `${k}=${v}`);
    for (const k of unset) args.push("--unset", k);
    for (const [k, v] of Object.entries(cond)) args.push("--if", `${k}=${v}`);
    for (const k of ifUnset) args.push("--if-unset", k);
    const answer = this.#board(args);
    return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
  }
  reply(seq, body) {
    const answer = this.#board(["reply", String(seq), body]);
    return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
  }
  closeItem(item, note) {
    const answer = this.#call(["cmd", "item.close", JSON.stringify({ item, proof: { kind: "manual", note } })]);
    return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
  }
  /** `repo` (`owner/name`): the one they are in, so another repository's pages of the same path are left alone. */
  checkWatchPaths(paths, commit, repo) {
    const args = { paths, commit };
    if (repo) args.repo = repo;
    if (this.project) args.project = this.project;
    const answer = this.#call(["cmd", "wiki.check_watch_paths", JSON.stringify(args)]);
    return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
  }
  #cmd(name, args) {
    return this.#call(["cmd", name, JSON.stringify(args)]);
  }
  /** One of the reads offered beside the commands (`pill-hub read <name> '<json>'`): record.rows, job.output, sandbox.destroy. */
  #read(name, args) {
    return this.#call(["read", name, JSON.stringify(args)]);
  }
  /** Rows of one record collection (`pill-hub read record.rows`): an array, or throws. */
  rows(args) {
    const answer = this.#read("record.rows", args);
    if (answer.ok === false) throw new Error(`record.rows ${args.collection}: ${errorText(answer)}`);
    return rowsOf(answer);
  }
  /**
   * Takes `item` off the merge queue's holds, so a root ejected for a rebase
   * is ready work again at once: each open wait of the item on a hold (its
   * `waits_on`, read by id), whose hold (read by id) is active and has a
   * `reason` starting `merge-queue:`, is removed with `wait.remove`. The hold
   * itself stays: it may park other queued items (`hold.release` would let
   * every one of them go). Best effort: { ok, released[] (hold ids the item
   * no longer waits on), error? }; no such wait is ok.
   */
  releaseMergeHold(item, seq = null) {
    let row;
    try {
      row = this.rows({ collection: "items", id: item, view: "full" }).find((r) => r?.id === item) || null;
    } catch (err) {
      return { ok: false, released: [], error: err.message };
    }
    if (!row) return { ok: true, released: [] };
    const holdIds = [];
    for (const w of row.waits_on || []) {
      if (!w || w.resolved) continue;
      const on = w.on || w;
      if (on?.kind === "hold" && typeof on.hold === "string" && !holdIds.includes(on.hold)) holdIds.push(on.hold);
    }
    const released = [];
    const errors = [];
    for (const hold of holdIds) {
      let h;
      try {
        h = this.rows({ collection: "holds", id: hold, view: "full" }).find((r) => r?.id === hold) || null;
      } catch (err) {
        errors.push(`${hold}: ${err.message}`);
        continue;
      }
      if (!h || String(h.state || "").toLowerCase() !== "active" || !String(h.reason || "").startsWith(MERGE_HOLD_PREFIX)) continue;
      const answer = this.#cmd("wait.remove", { waiter: { kind: "item", item }, on: { kind: "hold", hold } });
      if (answer.ok === true) released.push(hold);
      else errors.push(`${hold}: ${errorText(answer)}`);
    }
    return errors.length ? { ok: false, released, error: errors.join("; ") } : { ok: true, released };
  }
  /** A thread's row (`record.rows` collection `threads`), or null. */
  readThread(threadId) {
    return this.rows({ collection: "threads", id: threadId, view: "full" }).find((r) => r?.id === threadId) || null;
  }
  /**
   * Asks for a thread's session to be rotated in place (`thread.rotate`): it
   * keeps its id, and its next turn starts a fresh session told `handoff`
   * (the hub keeps at most 2000 characters). Nothing running is stopped.
   * Never `thread.send` or `thread.steer`, which could cap what it may push.
   */
  rotateThread(threadId, { includeRecent = true, handoff = null } = {}) {
    const answer = this.#cmd("thread.rotate", { thread: threadId, include_recent: includeRecent, ...(handoff ? { handoff } : {}) });
    return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
  }
  /** Starts a job (`pill-hub cmd job.start`): { ok, job } or { ok: false, error }. */
  startJob({ thread, command, sandbox = null, notifyOnEnd = false }) {
    const args = { thread, command, notify_on_end: notifyOnEnd };
    if (sandbox) args.sandbox = sandbox;
    const answer = this.#cmd("job.start", args);
    if (answer.ok === false) return { ok: false, error: errorText(answer) };
    const job = findJobId(answer);
    return job ? { ok: true, job } : { ok: false, error: `job.start gave no job id: ${JSON.stringify(answer).slice(0, 300)}` };
  }
  /** A job's row (`record.rows` collection `jobs`), or null. */
  readJob(job) {
    return this.rows({ collection: "jobs", id: job, view: "full" }).find((r) => r?.id === job) || null;
  }
  /**
   * One page of what a job printed (`pill-hub read job.output`), whose answer
   * is `{ chunks: [{ stream, text }], next, end, dropped }`: { ok, text, next, more }.
   */
  jobOutput(job, after = 0) {
    const answer = this.#read("job.output", { job, after });
    if (answer.ok === false) return { ok: false, error: errorText(answer), text: "", next: after };
    const r = answer.result ?? answer;
    const text = Array.isArray(r?.chunks) ? r.chunks.map((c) => c?.text ?? "").join("") : typeof r === "string" ? r : "";
    const next = Number(r?.next);
    const at = Number.isFinite(next) ? next : after;
    const end = Number(r?.end);
    return { ok: true, text, next: at, more: Number.isFinite(end) ? at < end : r?.more, dropped: !!r?.dropped };
  }
  /** Destroys a sandbox a job kept (`pill-hub read sandbox.destroy`, a read that writes). */
  destroySandbox(sandbox) {
    const answer = this.#read("sandbox.destroy", { sandbox });
    return answer.ok === true ? { ok: true } : { ok: false, error: errorText(answer) };
  }
  /**
   * Runs a job in a sandbox and waits for its end: job.start, then its row
   * (`record.rows`) every `pollMs` until it ends or `timeoutS` (+5 min) is
   * up, then all it printed (`job.output`). Never a sandbox CLI.
   * Returns { ok, jobId, state, exitCode, output, sandboxId, error }.
   */
  runSandboxJob({ thread, command, sandbox, timeoutS = 3 * 3600, pollMs = 5_000, maxOutputBytes = 32 * 1024 * 1024 }) {
    const started = this.startJob({ thread, command, sandbox });
    if (!started.ok) return { ok: false, jobId: null, state: null, exitCode: null, output: "", sandboxId: null, error: started.error };
    const jobId = started.job;
    const deadline = this.now() + (timeoutS + 300) * 1000;
    let row = null;
    for (;;) {
      try {
        row = this.readJob(jobId);
      } catch (err) {
        row = row || null;
        if (this.now() > deadline) return { ok: false, jobId, state: null, exitCode: null, output: "", sandboxId: null, error: err.message };
      }
      const st = String(row?.state || "").toLowerCase();
      if (["done", "failed", "stopped"].includes(st)) break;
      if (this.now() > deadline) return { ok: false, jobId, state: st || null, exitCode: null, output: "", sandboxId: row?.sandbox_id || null, error: `job ${jobId} did not end in ${timeoutS}s` };
      this.sleep(pollMs);
    }
    let output = "";
    let after = 0;
    for (let page = 0; page < 10_000 && Buffer.byteLength(output) < maxOutputBytes; page++) {
      const chunk = this.jobOutput(jobId, after);
      if (!chunk.ok || !chunk.text || chunk.next <= after) break;
      output += chunk.text;
      after = chunk.next;
      if (chunk.more === false) break;
    }
    const exitCode = row.exit_code ?? null;
    const state = String(row.state).toLowerCase();
    // The hub's own words (`log`: why it failed or stopped) stay apart from what the command printed (`output_tail`):
    // only the former may say the sandbox is gone.
    const hubLog = row.log || null;
    return {
      ok: state === "done" && exitCode === 0,
      jobId,
      state,
      exitCode,
      output,
      sandboxId: row.sandbox_id || null,
      hubLog,
      outputTail: row.output_tail || null,
      error: hubLog || (exitCode === null && state !== "done" ? `job ${jobId} ${state} without an exit code` : null),
    };
  }
}

/** The rows in a `record.rows` answer, however it is wrapped. */
export function rowsOf(answer) {
  const seen = new Set();
  const walk = (node, depth) => {
    if (!node || typeof node !== "object" || depth > 5 || seen.has(node)) return null;
    seen.add(node);
    if (Array.isArray(node)) return node.every((r) => r && typeof r === "object" && !Array.isArray(r)) ? node : null;
    for (const key of ["rows", "entries", "items", "result", "output", "answer", "data"]) {
      const found = node[key] !== undefined ? walk(node[key], depth + 1) : null;
      if (found) return found;
    }
    return null;
  };
  return walk(answer, 0) || [];
}

/** A `job_…` id in a job.start answer. */
function findJobId(answer) {
  // The hub answers `{ ok, result: { output: { kind: "created", row: { kind: "job", id } }, revision, op } }`.
  const look = (node, depth) => {
    if (!node || typeof node !== "object" || depth > 5) return null;
    for (const key of ["id", "job", "op"]) if (typeof node[key] === "string" && /^job_/.test(node[key])) return node[key];
    for (const key of ["result", "output", "row", "answer", "job"]) {
      const found = look(node[key], depth + 1);
      if (found) return found;
    }
    return null;
  };
  return look(answer, 0);
}

/** A saved board answer (or array of messages), read-only: for dry runs away from the hub. */
export class SnapshotBoard {
  constructor(file) {
    const data = JSON.parse(readFileSync(file, "utf8"));
    this.messages = messagesOf(data);
  }
  readReady(lane) {
    return this.messages.filter((m) => m.labels?.status === "ready" && normalizeLane(m.labels?.lane) === lane);
  }
  readAllReady() {
    return this.messages.filter((m) => m.labels?.status === "ready");
  }
  readMerging(lane) {
    return this.messages.filter((m) => m.labels?.status === "merging" && normalizeLane(m.labels?.lane) === lane);
  }
  readMessage(seq) {
    return this.messages.find((m) => m.seq === seq) || null;
  }
  label() {
    return { ok: false, error: "the snapshot board is read-only" };
  }
  reply() {
    return { ok: false, error: "the snapshot board is read-only" };
  }
  closeItem() {
    return { ok: false, error: "the snapshot board is read-only" };
  }
  checkWatchPaths() {
    return { ok: false, error: "the snapshot board is read-only" };
  }
}

function errorText(answer) {
  const e = answer?.error ?? answer?.rejected ?? answer;
  if (typeof e === "string") return e;
  const why = e?.reason || e?.message;
  if (why) return e.code ? `${e.code}: ${why}` : why;
  return JSON.stringify(e).slice(0, 400);
}

// ---------------------------------------------------------------------------
// Locks

/** A run's own identity, unique even among processes sharing one holder (lanes started by one thread). */
export function newRunId() {
  return `run_${process.pid}_${randomBytes(4).toString("hex")}`;
}

/**
 * Takes a lock post by compare-and-set, stamping `run` (this run: `opts.run`,
 * else a new one) and `claimed_at`; the result carries `run`. A lock held by
 * another run is never taken, even one of the same holder, except:
 * - the same run (`opts.run`) whose answer was lost on the way back;
 * - `reclaimOwn`: a run of the same holder that left a `run` label (a runner
 *   of ours that died); a lock with no `run` (taken by hand) is never reclaimed;
 * - `breakStaleMs`: a lock whose `claimed_at` is older than that.
 * Both CAS on the old holder and run and name them (`recoveredHolder`,
 * `recoveredRun`). A lock with no `claimed_at` is never judged stale.
 */
export function acquireLock(board, seq, holder, { retries = 0, waitMs = 0, sleep = sleepSync, breakStaleMs = null, now = Date.now, run: given = null, reclaimOwn = false } = {}) {
  const run = given || newRunId();
  let last = null;
  let state = null;
  for (let attempt = 0; attempt <= retries; attempt++) {
    const stamp = () => ({ lock: "claimed", holder, run, claimed_at: String(now()) });
    const res = board.label(seq, { if: { lock: "free" }, set: stamp() });
    if (res.ok) return { ok: true, run };
    last = res.error;
    try {
      state = board.readMessage(seq)?.labels || null;
    } catch {
      state = null;
    }
    const claimed = state?.lock === "claimed";
    if (claimed && given && state.holder === holder && state.run === given) {
      const again = board.label(seq, { if: { lock: "claimed", holder, run }, set: stamp() });
      if (again.ok) return { ok: true, run, reclaimed: true };
    }
    if (claimed && reclaimOwn && state.holder === holder && state.run && state.run !== run) {
      const took = board.label(seq, { if: { lock: "claimed", holder, run: state.run }, set: stamp() });
      if (took.ok) return { ok: true, run, reclaimed: true, recoveredHolder: holder, recoveredRun: state.run };
    }
    const at = Number(state?.claimed_at);
    const mine = state?.holder === holder && state?.run === run;
    if (breakStaleMs !== null && claimed && state.holder && !mine && Number.isFinite(at) && at > 0 && now() - at > breakStaleMs) {
      const broke = board.label(seq, { if: { lock: "claimed", holder: state.holder, ...(state.run ? { run: state.run } : {}) }, set: stamp() });
      if (broke.ok) return { ok: true, run, brokenStale: true, recoveredHolder: state.holder, recoveredRun: state.run || null };
    }
    if (attempt < retries) sleep(waitMs);
  }
  return { ok: false, run, error: last, holder: state?.holder || null, lockRun: state?.run || null, lock: state?.lock || null, claimedAt: state?.claimed_at || null };
}

/** Frees a lock this holder (and, given `run`, this run) has. */
export function releaseLock(board, seq, holder, head, run = null) {
  const set = { lock: "free" };
  if (head) set.head = head;
  return board.label(seq, { if: { lock: "claimed", holder, ...(run ? { run } : {}) }, set, unset: ["holder", "run", "claimed_at"] });
}

/** The seq a root is stacked on (`stacks_on`, else its alias `depends_on`), or null. */
export function stacksOn(labels) {
  const on = Number.parseInt(String(labels?.stacks_on || labels?.depends_on || "").replace(/^#/, ""), 10);
  return Number.isFinite(on) ? on : null;
}

/** A root whose only dependency is a `depends_on` that is not one `#seq`: it waits, since nothing can say it is met. */
function unreadableDependsOn(labels) {
  return !labels?.stacks_on && !!labels?.depends_on && !/^#?\d+$/.test(String(labels.depends_on).trim());
}

/** Splits `cands` (in batch order) into those that stay and those stacked, at any depth, on a seq in `gone`. */
export function dependentsOf(cands, gone) {
  const out = new Set(gone);
  const keep = [];
  const dropped = [];
  for (const cand of cands) {
    const on = stacksOn(cand.labels);
    if (on !== null && out.has(on)) {
      dropped.push({ cand, on });
      out.add(cand.seq);
    } else keep.push(cand);
  }
  return { keep, dropped };
}

const emptyStack = (base) => ({ tip: base, merged: [], ejected: [], waiting: [], rosterConflict: false, rosterError: null });

// ---------------------------------------------------------------------------
// One batch

/**
 * Runs one batch. `deps`: { git, board, verify?, worktree?, log?, sleep?, now?, leafCache?, unreleased? }.
 * Returns a summary: { status, lane, base, head, merged[], ejected[], deferred[], skipped[], recovered[], plan?, abort? }.
 * `status`: idle, lock-busy, merged, all-ejected, nothing-claimed, dry-run, or
 * (nothing pushed; ejections made earlier in the batch stand, every other root
 * back to ready) base-red, infra-error, main-busy, ai-attribution. An AI
 * runner identity stops it as ai-attribution before it claims anything.
 */
export function runBatch(opts, deps) {
  const { git, board } = deps;
  const log = deps.log || (() => {});
  const sleep = deps.sleep || sleepSync;
  const now = deps.now || Date.now;
  const lane = opts.lane;
  const laneLock = LOCKS[lane];
  const gitTimeout = opts.gitTimeoutMs ?? 120_000;
  const runId = opts.runId || newRunId();
  const lockOpts = { sleep, now, run: runId, breakStaleMs: opts.breakStaleLockMin ? opts.breakStaleLockMin * 60_000 : null };
  // Every root transition is this run's alone: another run of the same holder (another lane) keeps its own.
  const mineIf = { status: "merging", batch_holder: opts.holder, batch_run: runId };
  const CLAIM_LABELS = ["batch_holder", "batch_run", "claimed_at"];
  const summary = { status: "idle", lane, dryRun: !!opts.dryRun, holder: opts.holder, run: runId, merged: [], ejected: [], deferred: [], skipped: [], recovered: [], notes: [] };
  // This run's locks whose release failed, by seq. The process keeps them from batch to batch (`deps.unreleased`), so
  // an idle batch after the one that failed still says so, until a later release goes through or another run has the lock.
  const unreleased = deps.unreleased || new Map();
  const noteUnreleased = () => {
    if (unreleased.size > 0) summary.unreleasedLocks = [...unreleased.values()];
    else delete summary.unreleasedLocks;
  };
  noteUnreleased();
  // Lets go of one of this run's locks. Never a batch's failure: one that could not be released is logged and kept.
  const letGo = (lock, seq, head) => {
    const rel = releaseLock(board, seq, opts.holder, head, runId);
    unreleased.delete(seq);
    if (!rel.ok) {
      log(`${lock}: could not release: ${rel.error}`);
      unreleased.set(seq, { lock, seq, error: rel.error });
    }
    noteUnreleased();
  };
  // A lock not got because another run has it is not this run's any more, whatever its last release said.
  const lostLock = (seq, got) => {
    if (got.lock === "claimed" && got.lockRun !== runId) unreleased.delete(seq);
    noteUnreleased();
  };
  // Lanes C and C-leaf: the batch sized by what it touches (unless --max-batch said), C-leaf adopting leaf-only lane C roots.
  const dynamic = DYNAMIC_LANES.includes(lane) && !opts.maxBatchExplicit && opts.dynamicBatch !== false;
  const adopt = lane === "C-leaf" && opts.adoptLeafFromC !== false;
  const lookahead = opts.preflightLookahead ?? (DYNAMIC_LANES.includes(lane) ? DEFAULT_PREFLIGHT_LOOKAHEAD : 0);
  const leafCache = deps.leafCache || new Map();
  const extraRefs = new Set(); // refs/merge-train/<lane>/<seq> made for roots outside the batch (pre-flight)
  const hubPush = !opts.dryRun && pushesThroughHub(opts.pushMode, board, opts.remote);
  if (hubPush && opts.remote !== "origin") throw new Error(HUB_PUSHES_ORIGIN);
  if (hubPush && typeof board.pushThroughHub !== "function") throw new Error("--push-mode hub needs the thread's tool server (--transport mcp): this board cannot push");
  // Main as origin has it: with git, else (a checkout that holds no key) with the hub's.
  const fetchMain = () => {
    const res = git.try(["fetch", "--no-tags", "--quiet", opts.remote, `+refs/heads/${opts.main}:refs/remotes/${opts.remote}/${opts.main}`], { timeoutMs: gitTimeout });
    if (res.code === 0 || !board.hubGit || opts.remote !== "origin") return res;
    const got = board.fetchOrigin({ branch: opts.main, folder: git.repo });
    return got.ok ? { ...res, code: 0 } : { ...res, stderr: `${res.stderr.trim()}; through the hub: ${got.error}` };
  };
  let earlyBase;
  const baseNow = () => {
    if (earlyBase === undefined) {
      fetchMain();
      earlyBase = revParse(git, `refs/remotes/${opts.remote}/${opts.main}`);
    }
    return earlyBase;
  };
  const filesCache = new Map();
  const candidateFiles = (cand) => {
    const b = baseNow();
    if (!b) return null;
    const key = `${cand.seq}:${cand.labels.commit || cand.labels.branch || ""}:${b}`;
    if (filesCache.has(key)) return filesCache.get(key);
    let sha = cand.sha || null;
    if (!sha) {
      const r = resolveCandidate(git, cand, { remote: opts.remote, fetch: true, timeoutMs: gitTimeout, lane, hub: board });
      git.try(["update-ref", "-d", candidateRef(lane, cand.seq)]);
      sha = r.ok ? r.sha : null;
    }
    const files = sha ? branchFiles(git, b, sha) : null;
    filesCache.set(key, files);
    return files;
  };
  // An adopted lane C root goes back to lane C whenever it leaves C-leaf's hands without merging.
  const back = (cand) => (cand.adopted ? { set: { lane: cand.adoptedFrom || "C" }, unset: ["adopted_from"] } : { set: {}, unset: [] });

  // As it is configured, not as `insteadOf` rewrites it (a mirror's path names no repository).
  // Thrown when git never answered: taken for a checkout that names none, another repository's root would be ejected.
  const repo = repoOfUrl(askGit(git, ["config", "--get", `remote.${opts.remote}.url`]).stdout);
  let ready = [];
  let batch = [];
  const select = () => {
    const queued = sortCandidates(board.readReady(lane), lane);
    ready = queued.filter((c) => !otherRepo(c.labels, repo));
    const elsewhere = queued
      .filter((c) => otherRepo(c.labels, repo))
      .map((c) => ({ seq: c.seq, branch: c.labels.branch || null, reason: `repo=${otherRepo(c.labels, repo)} is another repository than this checkout's ${repo}` }));
    if (adopt) {
      const b = baseNow();
      if (b) {
        const have = new Set(ready.map((c) => c.seq));
        const adopted = adoptLeafCandidates({ git, posts: board.readReady("C"), base: b, cache: leafCache, scan: opts.adoptScan ?? 24, remote: opts.remote, timeoutMs: gitTimeout, lane, hub: board, repo, log })
          .filter((c) => !have.has(c.seq))
          .map((c) => ({ ...c, adoptedFrom: c.labels.lane || "C" }));
        if (adopted.length) ready = [...ready, ...adopted].sort((a, b2) => priorityRank(a.labels) - priorityRank(b2.labels) || a.seq - b2.seq);
      } else log(`lane ${lane}: ${opts.remote}/${opts.main} is not known here; adopting nothing from lane C`);
    }
    const picked = dynamic
      ? selectDynamicBatch(ready, { maxBatch: opts.maxBatch, hotMaxBatch: opts.hotMaxBatch ?? HOT_MAX_BATCH, board, filesOf: candidateFiles })
      : selectBatch(ready, opts.maxBatch, board);
    batch = picked.batch;
    summary.batchCap = picked.cap || null;
    if (picked.cap) log(`lane ${lane}: batch capped at ${picked.cap.size}: ${picked.cap.reason}`);
    summary.queue = ready.map((c) => ({ seq: c.seq, branch: c.labels.branch, priority: c.labels.priority || c.labels.prio || null, ...(c.adopted ? { adopted_from: c.adoptedFrom } : {}) }));
    summary.deferred = [...elsewhere, ...picked.deferred];
    for (const d of summary.deferred) log(`#${d.seq} ${d.branch}: waits (${d.reason})`);
  };
  const merging = () =>
    typeof board.readMerging === "function" ? board.readMerging(lane).filter((m) => m.labels?.status === "merging" && normalizeLane(m.labels?.lane) === lane) : [];

  select();
  if (opts.dryRun && typeof board.readAllReady === "function") {
    // Ready roots no lane will ever take: Hive labels them (Phase 1 root-label cleanup).
    summary.unlaned = board
      .readAllReady()
      .filter((m) => m.labels?.status === "ready" && !m.labels?.lane)
      .map((m) => ({ seq: m.seq, branch: m.labels.branch || null }))
      .sort((a, b) => a.seq - b.seq);
  }

  let recovered = null;
  if (opts.dryRun) {
    if (batch.length === 0) {
      log(`lane ${lane}: nothing ready`);
      return summary;
    }
    for (const f of runnerAiIdentity(git)) summary.notes.push(`runner git identity is AI-attributed (${f.text}): a live run stops at the ${AI_GUARD_STEP}`);
    summary.locks = {};
    for (const [name, seq] of Object.entries(LOCKS)) {
      if (name !== "main-push" && name !== lane) continue;
      const labels = board.readMessage(seq)?.labels || null;
      summary.locks[name] = { seq, lock: labels?.lock ?? "unknown", holder: labels?.holder ?? null, head: labels?.head ?? null, claimed_at: labels?.claimed_at ?? null };
    }
  } else {
    // Roots left merging matter to this run (its own, from an earlier batch of this process) and to a run that may
    // take over a dead run's (--reclaim-own, --break-stale-lock).
    const left = merging();
    const mayRecover = left.some((m) => m.labels.batch_holder === opts.holder && m.labels.batch_run === runId) || ((opts.reclaimOwn || lockOpts.breakStaleMs !== null) && left.length > 0);
    if (batch.length === 0 && !mayRecover) {
      log(`lane ${lane}: nothing ready`);
      return summary;
    }
    // A runner whose own commits would carry an AI identity never claims, verifies or locks anything: the push
    // gate would only stop it after all of that, batch after batch.
    const runnerAi = runnerAiIdentity(git);
    if (runnerAi.length > 0) {
      summary.status = "ai-attribution";
      summary.abort = { status: "ai-attribution", step: AI_GUARD_STEP, tail: runnerAi.map((f) => `${f.commit} ${f.text}`).join("\n"), log: null };
      log(`lane ${lane}: the runner's git identity is AI-attributed (${runnerAi.map((f) => f.text).join("; ")}); nothing claimed, locked or verified`);
      return summary;
    }
    const got = acquireLock(board, laneLock, opts.holder, { ...lockOpts, reclaimOwn: !!opts.reclaimOwn });
    if (!got.ok) {
      lostLock(laneLock, got);
      summary.status = "lock-busy";
      summary.lockHolder = got.holder;
      log(`lane ${lane}: lock #${laneLock} is ${got.lock || "taken"}${got.holder ? ` by ${got.holder}` : ""}; leaving the queue alone`);
      return summary;
    }
    if (got.recoveredHolder) {
      recovered = { holder: got.recoveredHolder, run: got.recoveredRun || null };
      summary.recoveredLockFrom = recovered.holder;
      summary.recoveredRun = recovered.run;
      log(
        got.brokenStale
          ? `lane ${lane}: lock #${laneLock} was stale (held by ${recovered.holder}${recovered.run ? ` run ${recovered.run}` : ""}); broken`
          : `lane ${lane}: lock #${laneLock} was held by our dead run ${recovered.run}; taken back (--reclaim-own)`,
      );
    } else if (got.reclaimed) log(`lane ${lane}: lock #${laneLock} was already this run's (a lost answer); kept`);
  }

  const worktree = deps.worktree || makeWorktree(git, opts.logDir);
  const verify =
    deps.verify ||
    (opts.verifyMode === "boat-warm" && !opts.dryRun ? makeBoatWarmVerifier({ git, board, opts: { ...opts, lane }, log, runJob: deps.runJob || null, now }) : makeVerifier({ git, worktree, opts, log }));
  const claimed = [];
  const resolved = new Map();
  let pushed = false;
  let head = null;
  try {
    if (!opts.dryRun) {
      // Roots left `merging` go back to ready first: this run's own (an earlier batch of this process), a dead run's
      // whose lock this run took over, or with --reclaim-own and a free lock, any run's of this holder (never a claim
      // made by hand, which has no batch_run). Whatever of them landed is then found on main and labelled merged by
      // the normal path. Roots of any other run (another lane's, a live one's) are never touched.
      const ours = (l) => l.batch_holder === opts.holder && l.batch_run === runId;
      const takenOver = (l) => recovered && l.batch_holder === recovered.holder && (!recovered.run || l.batch_run === recovered.run);
      const deadOwn = (l) => opts.reclaimOwn && !recovered && l.batch_holder === opts.holder && !!l.batch_run;
      for (const m of merging()) {
        if (!ours(m.labels) && !takenOver(m.labels) && !deadOwn(m.labels)) continue;
        const cond = { status: "merging", batch_holder: m.labels.batch_holder, ...(m.labels.batch_run ? { batch_run: m.labels.batch_run } : {}) };
        const adoptedBack = m.labels.adopted_from ? { set: { lane: m.labels.adopted_from }, unset: ["adopted_from"] } : { set: {}, unset: [] };
        const r = board.label(m.seq, { if: cond, set: { status: "ready", ...adoptedBack.set }, unset: [...CLAIM_LABELS, ...adoptedBack.unset] });
        if (r.ok) {
          summary.recovered.push(m.seq);
          log(`#${m.seq}: left merging by ${m.labels.batch_holder}${m.labels.batch_run ? ` run ${m.labels.batch_run}` : ""}; back to ready`);
        } else log(`#${m.seq}: could not put back to ready: ${r.error}`);
      }
      if (summary.recovered.length > 0) select();
      if (batch.length === 0) {
        log(`lane ${lane}: nothing ready`);
        return summary;
      }
      log(`lane ${lane}: ${ready.length} ready, taking ${batch.length}: ${batch.map((c) => `#${c.seq} ${c.labels.branch || c.labels.commit}`).join(", ")}`);
    } else {
      log(`lane ${lane}: ${ready.length} ready, taking ${batch.length}: ${batch.map((c) => `#${c.seq} ${c.labels.branch || c.labels.commit}`).join(", ")}`);
    }

    // `depends_on` says what `stacks_on` does: written again under the name every reader of the queue knows.
    for (const cand of ready) {
      if (!cand.labels.depends_on) continue;
      if (cand.labels.stacks_on) {
        if (stacksOn(cand.labels) === stacksOn({ depends_on: cand.labels.depends_on })) continue;
        const both = `stacks_on=${cand.labels.stacks_on} counts; depends_on=${cand.labels.depends_on} is ignored`;
        log(`#${cand.seq}: ${both}`);
        summary.notes.push(`#${cand.seq}: ${both}`);
        continue;
      }
      const on = unreadableDependsOn(cand.labels) ? null : stacksOn(cand.labels);
      const note = on === null ? `depends_on=${cand.labels.depends_on} is no #seq, so it waits: set stacks_on=<seq>` : `depends_on=${cand.labels.depends_on} is read as stacks_on=${on}`;
      log(`#${cand.seq}: ${note}`);
      summary.notes.push(`#${cand.seq}: ${note}`);
      if (on === null || opts.dryRun) continue;
      const res = board.label(cand.seq, { if: { status: "ready", depends_on: cand.labels.depends_on }, ifUnset: ["stacks_on"], set: { stacks_on: String(on) } });
      if (!res.ok) log(`#${cand.seq}: could not label stacks_on: ${res.error}`);
    }

    // Claim the candidates.
    for (const cand of batch) {
      if (opts.dryRun) {
        claimed.push(cand);
        continue;
      }
      const claim = { status: "merging", batch_holder: opts.holder, batch_run: runId, claimed_at: String(now()) };
      // An adopted root is taken from lane C only while it is still lane C's and ready; it merges as C-leaf's.
      const res = cand.adopted
        ? board.label(cand.seq, { if: { status: "ready", lane: cand.adoptedFrom }, set: { ...claim, lane: "C-leaf", adopted_from: cand.adoptedFrom } })
        : board.label(cand.seq, { if: { status: "ready" }, set: claim });
      if (res.ok) claimed.push(cand);
      else {
        summary.skipped.push({ seq: cand.seq, branch: cand.labels.branch, reason: `not claimed: ${res.error}` });
        log(`#${cand.seq}: someone else has it (${res.error})`);
      }
    }

    const gone = new Set();
    const drop = (cand) => {
      const i = claimed.indexOf(cand);
      if (i >= 0) claimed.splice(i, 1);
      gone.add(cand.seq);
    };
    const eject = (e) => {
      const entry = { seq: e.cand.seq, branch: e.cand.labels.branch || null, item: e.cand.labels.item || null, kind: e.kind, reason: e.reason, files: e.files || [], log: e.logFile || null };
      if (e.findings) entry.findings = e.findings;
      summary.ejected.push(entry);
      log(`#${e.cand.seq} ${entry.branch}: ejected (${e.kind}): ${e.reason}${entry.files.length ? ` [${entry.files.join(", ")}]` : ""}`);
      drop(e.cand);
      if (opts.dryRun) return;
      const b = back(e.cand);
      const res = board.label(e.cand.seq, { if: mineIf, set: { status: "needs-rebase", ...b.set }, unset: [...CLAIM_LABELS, ...b.unset] });
      if (!res.ok) log(`#${e.cand.seq}: could not label needs-rebase: ${res.error}`);
      board.reply(e.cand.seq, ejectBody(entry, e));
      // Zero hold pollution: the item's merge-queue hold goes with the root, so its rebase is ready work at once.
      if (res.ok) releaseHoldOf(board, entry.item, e.cand.seq, log);
    };
    // A root stacked on one that left the batch, or that the hub could not hand over, waits (back to ready): it is not at fault.
    const defer = (d) => {
      const entry = { seq: d.cand.seq, branch: d.cand.labels.branch || null, reason: d.reason || `stacks on #${d.on}, which left this batch` };
      summary.deferred.push(entry);
      log(`#${entry.seq} ${entry.branch}: waits (${entry.reason})`);
      drop(d.cand);
      if (opts.dryRun) return;
      const b = back(d.cand);
      const res = board.label(d.cand.seq, { if: mineIf, set: { status: "ready", ...b.set }, unset: [...CLAIM_LABELS, ...b.unset] });
      if (!res.ok) log(`#${d.cand.seq}: could not put back to ready: ${res.error}`);
    };
    const prune = (cands) => {
      const { keep, dropped } = dependentsOf(cands, gone);
      for (const d of dropped) defer(d);
      return keep;
    };

    // Where main is, and where each branch is.
    const fetched = fetchMain();
    if (fetched.code !== 0) log(`fetch ${opts.remote}/${opts.main}: ${(fetched.stderr || (fetched.timedOut ? "timed out" : "")).trim()} (using the ref already here)`);
    let base = revParse(git, `refs/remotes/${opts.remote}/${opts.main}`);
    if (!base) throw new Error(`${opts.remote}/${opts.main} is not known here`);
    summary.base = base;

    const notesBySeq = new Map();
    let live = [];
    for (const cand of claimed.slice()) {
      const r = resolveCandidate(git, cand, { remote: opts.remote, fetch: true, timeoutMs: gitTimeout, lane, hub: board });
      if (!r.ok && r.retry) {
        defer({ cand, reason: r.reason });
        continue;
      }
      if (!r.ok) {
        eject({ cand, kind: "missing", reason: r.reason });
        continue;
      }
      for (const note of r.notes) {
        log(`#${cand.seq}: ${note}`);
        summary.notes.push(`#${cand.seq}: ${note}`);
      }
      if (r.notes.length) notesBySeq.set(cand.seq, r.notes);
      resolved.set(cand.seq, r.sha);
      live.push(cand);
    }
    live = prune(live);

    // Lookahead pre-flight: the next ready roots that already conflict with main leave the queue now, not in a batch.
    if (lookahead > 0) {
      const inBatch = new Set(batch.map((c) => c.seq));
      const next = ready.filter((c) => !inBatch.has(c.seq)).slice(0, lookahead);
      for (const c of next) extraRefs.add(c.seq);
      const pf = preflightCandidates({ git, board, base, candidates: next, resolved: new Map(), opts: { ...opts, lane, dryRun: !!opts.dryRun }, log });
      summary.preflightEjected = pf.ejected;
      summary.preflightChecked = pf.checked;
    }

    // Stack, regenerate the roster (a failure there is a red check like any other), verify, bisect.
    const build = (onto, cands) => {
      const st = stackBranches(git, onto, cands, resolved, { lane });
      let tip = st.tip;
      let rosterError = null;
      const touched = st.merged.some((m) => touchesIntegrations(m.files)) || st.rosterConflict;
      if (touched && st.merged.some((m) => !m.already)) {
        try {
          tip = regenerateRoster(git, worktree, tip, log);
        } catch (err) {
          rosterError = err.message;
        }
      }
      // What the regeneration commit (if any) changed: no merged branch's files carry it.
      return { ...st, tip, rosterError, generated: changedFiles(git, st.tip, tip) };
    };
    // Built with conflicts ejected and their dependents deferred, until nothing more leaves.
    const settle = (onto, cands) => {
      let st = cands.length ? build(onto, cands) : emptyStack(onto);
      for (;;) {
        for (const e of st.ejected) eject(e);
        for (const w of st.waiting || []) defer(w);
        const inStack = st.merged.map((m) => m.cand);
        const keep = prune(inStack);
        if (keep.length === inStack.length) return st;
        st = keep.length ? build(onto, keep) : emptyStack(onto);
      }
    };
    const verifyFn = opts.verify ? verify : () => ({ ok: true, steps: [] });
    let stack = settle(base, live);
    live = stack.merged.map((m) => m.cand);
    const reverify = () => {
      const out = verifyAndBisect({ git, base, live, stack, build, verify: verifyFn, baseRoster: (b) => rosterRunsOn(worktree, b), log });
      for (const e of out.ejected) eject(e);
      for (const d of out.deferred) defer(d);
      live = out.live;
      stack = out.stack;
    };
    const abort = (err) => {
      summary.status = err.status;
      summary.abort = { status: err.status, step: err.detail.step || null, tail: err.detail.tail || null, log: err.detail.logFile || null };
      // Worded as humanSummary words it: ejections made earlier in the batch stand.
      const after = stoppedOutcome(summary.ejected.length, opts.dryRun);
      if (err.status === "base-red") {
        summary.baseFailedStep = err.detail.step || null;
        log(`main red at ${err.detail.step}: ${after}`);
      } else if (err.status === "infra-error") {
        log(`infra failure at ${err.detail.step} (twice): ${after}`);
      } else log(`${err.message}: ${after}`);
      for (const line of abortTailHead(summary.abort)) log(`  ${line}`);
      return summary;
    };

    try {
      if (live.length > 0) reverify();
      if (!opts.verify) log("verify: skipped");
      if (opts.dryRun) {
        const dir = live.length > 0 ? worktree.checkout(stack.tip) : null;
        const files = changedFiles(git, base, stack.tip);
        summary.plan = dir ? planVerification(files, treeFs(dir), { lane, docOnly: docOnlyRust(git, base, stack.tip, files) }).map((st) => st.name) : [];
      }

      if (live.length === 0) {
        summary.status = summary.ejected.length > 0 ? "all-ejected" : summary.skipped.length > 0 ? "nothing-claimed" : "idle";
        return summary;
      }

      if (opts.dryRun) {
        summary.status = "dry-run";
        summary.head = stack.tip;
        for (const m of stack.merged) summary.merged.push(mergedEntry(m, stack.tip));
        return summary;
      }

      // Whether main's move since `old` touches what this batch is checked for: then the batch is checked again.
      const needsReverify = (old, moved) => {
        if (stack.rosterError) return true;
        if (!opts.verify || opts.reverifyOnMove === false) return false;
        if (opts.reverifyOnMove === "always" || opts.reverifyOnMove === true) return true;
        const files = changedFiles(git, old, moved);
        if (files.length === 0) return false;
        if (opts.verifyCmd) return true;
        const fs = treeFs(worktree.checkout(stack.tip));
        const hit = reverifyOverlap(planVerification(changedFiles(git, moved, stack.tip), fs, { lane }), planVerification(files, fs, { lane }));
        log(hit ? `main's move overlaps this batch's checks (${hit})` : "main's move is disjoint from this batch's checks");
        return !!hit;
      };

      // `<tip>:main`, never forced: by git, or by the hub from a local branch made for it alone.
      const pushMain = (tip) => {
        if (!hubPush) {
          const res = git.try(["push", "--quiet", opts.remote, `${tip}:refs/heads/${opts.main}`], { timeoutMs: gitTimeout });
          return res.code === 0 ? { ok: true } : { ok: false, final: false, error: (res.stderr || (res.timedOut ? "timed out" : "")).trim() };
        }
        // Every branch was on main already: there is nothing to publish.
        if (tip === base) return { ok: true };
        const branch = `merge-train/${lane}-${runId}`;
        git(["update-ref", `refs/heads/${branch}`, tip]);
        try {
          return board.pushThroughHub({ folder: git.repo, branch, base, commit: tip, to: opts.main, note: `merge-train lane ${lane}: ${live.map((c) => `#${c.seq}`).join(", ")}` });
        } finally {
          git.try(["update-ref", "-d", `refs/heads/${branch}`]);
        }
      };

      // Push under main-push. A re-verify never holds it: main-push is let go, the batch checked, and taken again.
      for (let cycle = 0; ; cycle++) {
        const mainLock = acquireLock(board, LOCKS["main-push"], opts.holder, { ...lockOpts, retries: opts.lockRetries ?? 20, waitMs: opts.lockWaitMs ?? 15_000 });
        if (!mainLock.ok) {
          lostLock(LOCKS["main-push"], mainLock);
          throw new Error(`main-push lock #${LOCKS["main-push"]} stayed ${mainLock.lock || "taken"}${mainLock.holder ? ` by ${mainLock.holder}` : ""}`);
        }
        let again = false;
        try {
          for (let attempt = 0; ; attempt++) {
            fetchMain();
            const moved = revParse(git, `refs/remotes/${opts.remote}/${opts.main}`);
            if (moved && moved !== base) {
              const old = base;
              log(`main moved ${old.slice(0, 10)} -> ${moved.slice(0, 10)}; stacking again on it`);
              base = moved;
              summary.base = base;
              stack = settle(base, live);
              live = stack.merged.map((m) => m.cand);
              if (live.length === 0) break;
              if (needsReverify(old, moved)) {
                again = true;
                break;
              }
            }
            // The last word before main moves: every commit main would gain, the train's own included.
            const leaked = aiAttribution(git, `${base}..${stack.tip}`);
            if (leaked.length > 0) {
              throw new BatchAbort("ai-attribution", {
                step: AI_GUARD_STEP,
                tail: [`${aiSummary(leaked)} in ${base.slice(0, 10)}..${stack.tip.slice(0, 10)}:`, ...leaked.map((f) => `${f.commit} ${f.text}`)].join("\n"),
              });
            }
            const res = pushMain(stack.tip);
            // An answer lost on the way back (a timeout) is not a push that failed: main itself says which.
            const landed = () => {
              fetchMain();
              const at = revParse(git, `refs/remotes/${opts.remote}/${opts.main}`);
              return !!at && at !== base && isAncestor(git, stack.tip, at);
            };
            if (res.ok || landed()) {
              pushed = true;
              head = stack.tip;
              log(`pushed ${stack.tip.slice(0, 10)} to ${opts.remote}/${opts.main}${hubPush ? " through the hub" : ""}${res.ok ? "" : ` (its answer was lost: ${res.error.split("\n").pop()})`}`);
              break;
            }
            if (res.final || attempt >= (opts.pushRetries ?? 3)) throw new Error(`${hubPush ? "hub" : "git"} push ${opts.remote} ${opts.main} failed: ${res.error}`);
            log(`push refused (${res.error.split("\n").pop()}); trying again`);
          }
        } finally {
          letGo("main-push lock", LOCKS["main-push"], head);
        }
        if (!again || live.length === 0) break;
        if (cycle + 1 >= (opts.maxReverify ?? 3)) throw new BatchAbort("main-busy", { step: `main moved under the batch ${cycle + 1} times while it was re-verified` });
        log("re-verifying on the new main, without main-push");
        reverify();
        if (live.length === 0) break;
      }
    } catch (err) {
      if (err instanceof BatchAbort && !pushed) return abort(err);
      throw err;
    }

    summary.base = base;
    if (!pushed) {
      summary.status = summary.ejected.length > 0 ? "all-ejected" : "idle";
      return summary;
    }
    summary.status = "merged";
    summary.head = head;

    // Bookkeeping, one candidate at a time: a failure here never undoes the push.
    const paths = new Set();
    for (const m of stack.merged) {
      const entry = mergedEntry(m, head);
      summary.merged.push(entry);
      for (const f of m.files) paths.add(f);
      const i = claimed.indexOf(m.cand);
      if (i >= 0) claimed.splice(i, 1);
      try {
        const res = board.label(m.cand.seq, { if: mineIf, set: { status: "merged", main_commit: entry.main_commit }, unset: CLAIM_LABELS });
        if (!res.ok) log(`#${m.cand.seq}: could not label merged: ${res.error}`);
        const notes = notesBySeq.get(m.cand.seq) || [];
        board.reply(
          m.cand.seq,
          `Merged to \`${opts.main}\` at \`${entry.main_commit.slice(0, 10)}\` by pill-merge-train (lane ${lane}, head \`${head.slice(0, 10)}\`, reviewed \`${m.sha.slice(0, 10)}\`).${notes.length ? `\n\nNote: ${notes.join("; ")}.` : ""}`,
        );
        if (m.cand.labels.item) {
          const closed = board.closeItem(m.cand.labels.item, `Merged to ${opts.main} at ${entry.main_commit} by pill-merge-train (waves/merges #${m.cand.seq}, lane ${lane}).`);
          entry.item_closed = closed.ok;
          if (!closed.ok) log(`#${m.cand.seq}: could not close ${m.cand.labels.item}: ${closed.error}`);
        }
      } catch (err) {
        log(`#${m.cand.seq}: bookkeeping failed: ${err.message}`);
      }
    }
    for (const f of stack.generated || []) paths.add(f);
    if (paths.size > 0) {
      const res = board.checkWatchPaths([...paths].sort(), head, mergedRepo(stack.merged, repo));
      if (!res.ok) log(`wiki watch paths: ${res.error}`);
    }
    return summary;
  } finally {
    // Put back anything still claimed, unless it is already on main.
    if (!opts.dryRun) {
      for (const cand of claimed) {
        if (pushed) continue;
        const b = back(cand);
        const res = board.label(cand.seq, { if: mineIf, set: { status: "ready", ...b.set }, unset: [...CLAIM_LABELS, ...b.unset] });
        if (!res.ok) log(`#${cand.seq}: could not put back to ready: ${res.error}`);
      }
      letGo(`lane ${lane} lock`, laneLock, head);
    }
    for (const seq of new Set([...resolved.keys(), ...batch.map((c) => c.seq), ...extraRefs])) git.try(["update-ref", "-d", candidateRef(lane, seq)]);
    if (!deps.worktree) worktree.dispose();
  }
}

/**
 * Verifies the stack; when red, finds the smallest failing prefix (binary
 * search: each culprit costs about log2(n) checks) and ejects that branch,
 * then goes again on the rest. A branch is blamed only once main itself
 * passes the failing step on the same files: if main fails it, the batch
 * stops (`base-red`) and nobody is ejected. A check killed by a timeout or
 * signal is run once more; killed again, the batch stops (`infra-error`).
 * Stops throw BatchAbort; nothing found so far is applied. Returns
 * { live, stack, ejected, deferred } for the caller to apply.
 */
export function verifyAndBisect({ git, base, live, stack: given = null, build, verify, baseRoster = null, log = () => {}, retries = 1 }) {
  const ejected = [];
  const deferred = [];
  const gone = new Set();
  const check = (args) => {
    let r = verify(args);
    for (let i = 0; !r.ok && r.infra && i < retries; i++) {
      log(`verify: ${r.failed || "check"} was killed (${r.timedOut ? "timed out" : r.signal || `exit ${r.code}`}); once more`);
      r = verify(args);
    }
    if (!r.ok && r.infra) throw new BatchAbort("infra-error", { step: r.failed || "check", tail: r.tail, logFile: r.logFile });
    return r;
  };
  const verifyStack = (st) => (st.rosterError ? { ok: false, failed: ROSTER_STEP, tail: tail(st.rosterError) } : check({ tip: st.tip, base }));
  const baseGreen = new Set();
  const assertBaseGreen = (failingTip, failing) => {
    const files = changedFiles(git, base, failingTip);
    const key = `${failing.failed}\0${files.join("\n")}`;
    if (baseGreen.has(key)) return;
    let r;
    if (failing.failed === ROSTER_STEP) {
      r = baseRoster ? baseRoster(base) : { ok: true };
      if (!r.ok && r.infra) throw new BatchAbort("infra-error", { step: ROSTER_STEP, tail: r.tail });
    } else r = check({ tip: base, base, files, onlyStep: failing.failed, ...(failing.docOnly?.length ? { docOnly: failing.docOnly } : {}) });
    if (!r.ok) throw new BatchAbort("base-red", { step: failing.failed, tail: r.tail || failing.tail, logFile: r.logFile || failing.logFile });
    baseGreen.add(key);
  };
  const settle = (cands) => {
    let st = cands.length ? build(base, cands) : emptyStack(base);
    for (;;) {
      for (const e of st.ejected) {
        ejected.push(e);
        gone.add(e.cand.seq);
      }
      for (const w of st.waiting || []) {
        deferred.push(w);
        gone.add(w.cand.seq);
      }
      const inStack = st.merged.map((m) => m.cand);
      const { keep, dropped } = dependentsOf(inStack, gone);
      if (dropped.length === 0) return st;
      for (const d of dropped) {
        deferred.push(d);
        gone.add(d.cand.seq);
      }
      st = keep.length ? build(base, keep) : emptyStack(base);
    }
  };

  let stack = given || settle(live.slice()); // a given stack's ejections are the caller's
  let current = stack.merged.map((m) => m.cand);
  while (current.length > 0) {
    const res = verifyStack(stack);
    if (res.ok) return { live: current, stack, ejected, deferred };
    // Red main fails every prefix: find that out before bisecting rather than after.
    if (current.length > 1) assertBaseGreen(stack.tip, res);
    let failing = res;
    let failingTip = stack.tip;
    let hi = current.length; // prefix `hi` fails
    let lo = 1; // prefixes shorter than `lo` pass (the empty one is main, checked above)
    if (current.length > 1) log(`verify: red with ${current.length} branches (${res.failed}); bisecting`);
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2);
      const prefix = build(base, current.slice(0, mid));
      const r = verifyStack(prefix);
      if (r.ok) lo = mid + 1;
      else {
        hi = mid;
        failing = r;
        failingTip = prefix.tip;
      }
    }
    assertBaseGreen(failingTip, failing);
    const culprit = current[hi - 1];
    ejected.push({
      cand: culprit,
      kind: "verify",
      reason: `verification failed: ${failing.failed || "check"}${current.length > 1 ? ` (bisected: first failing prefix is ${hi} of ${current.length})` : ""}`,
      logFile: failing.logFile,
      tail: failing.tail,
    });
    gone.add(culprit.seq);
    const { keep, dropped } = dependentsOf(
      current.filter((c) => c !== culprit),
      gone,
    );
    for (const d of dropped) {
      deferred.push(d);
      gone.add(d.cand.seq);
    }
    stack = settle(keep);
    current = stack.merged.map((m) => m.cand);
  }
  return { live: [], stack: emptyStack(base), ejected, deferred };
}

/** The repository every merged candidate's `repo` label names (labelRepo, as `owner/name`, `own` being the checkout's); none when one names none, a bare name or another. */
export function mergedRepo(merged, own = null) {
  const repos = new Set(merged.map((m) => repoName(labelRepo(m.cand.labels.repo, own))));
  const [repo] = repos;
  return repos.size === 1 && repo ? repo : undefined;
}

function mergedEntry(m, head) {
  return {
    seq: m.cand.seq,
    branch: m.cand.labels.branch || null,
    item: m.cand.labels.item || null,
    reviewed: m.sha,
    main_commit: m.already ? head : m.mergeCommit,
    strategy: m.already ? "already-on-main" : m.squash ? "squash" : "merge",
    files: m.files.length,
  };
}

/** `s` as a Markdown code span, its fence longer than any run of backticks in it. */
export function codeSpan(s) {
  const longest = Math.max(0, ...(String(s).match(/`+/g) || []).map((r) => r.length));
  const fence = "`".repeat(longest + 1);
  const pad = longest > 0 || /^\s|\s$/.test(s) ? " " : "";
  return `${fence}${pad}${s}${pad}${fence}`;
}

function ejectBody(entry, e) {
  const lines = [`**pill-merge-train: ejected from the lane batch** (\`status=needs-rebase\`): ${entry.reason}.`];
  if (e.kind === "ai-attribution") {
    const shown = e.findings.slice(0, 20);
    lines.push("", "AI attribution on the branch (commit, then the trailer or the `author:`/`committer:`):", ...shown.map((f) => `- ${codeSpan(f)}`));
    if (e.findings.length > shown.length) {
      // Only the commits named are rewritten, so the rest are named too, each with what is at fault on it (as the
      // hub does): trailers come first, and the advice resets an author only "where an AI author is named".
      const faults = (findings) => new Set(findings.map((f) => f.replace(/^(\S+) (?:(author|committer): )?.*$/s, (_, id, who) => `${id} ${who ?? "trailer"}`)));
      const said = faults(shown);
      const rest = [...faults(e.findings)].filter((f) => !said.has(f));
      const on = rest.length === 0 ? "" : `: ${rest.slice(0, 200).join(", ")}${rest.length > 200 ? ", and others the next run names" : ""}`;
      lines.push(`- (and ${e.findings.length - shown.length} more${on})`);
    }
  }
  if (e.rewrite) {
    lines.push("", "To fix, on the branch:", "", ...e.rewrite);
    lines.push("", "Push with `pill/scripts/wip-push.sh` (it refuses AI attribution), then set the root back to `status=ready` with the new `commit` (Review 1 approved the old one: say what changed).");
    return lines.join("\n");
  }
  if (entry.files.length > 0) lines.push("", "Conflicting files:", ...entry.files.map((f) => `- \`${f}\``));
  if (e.tail) lines.push("", "Failing output (tail):", "```", e.tail.slice(-6000), "```");
  if (entry.log) lines.push("", `Full log on the runner: \`${entry.log}\``);
  lines.push("", "Rebase onto `origin/main`, push, and set the root back to `status=ready` with the new `commit`.");
  return lines.join("\n");
}

// ---------------------------------------------------------------------------
// The drainer's own session

const THREAD_ID = /^thr_[0-9A-HJKMNP-TV-Z]+$/i;

/** The thread whose session runs the train: PILL_THREAD, else the holder when it is a thread's id, else null. */
export function drainerThread(holder, env = process.env) {
  return [env.PILL_THREAD, holder].find((id) => THREAD_ID.test(id || "")) || null;
}

/** What a stop leaves to do before the lane can merge again; any other status just goes on. */
const STOP_FIX = {
  "base-red": "get main green at that check",
  "infra-error": "find what killed that check (no branch is blamed)",
  "ai-attribution": "clear the AI attribution the runner's log names",
};

/**
 * The note the drainer's next session starts with: how the last batch ended
 * and why, main's head when the batch read one, which of this run's locks may
 * still be held, and what to do next. Hub and board text in it is cut short:
 * the hub keeps at most 2000 characters.
 */
export function drainerHandoff({ lane, status = null, abort = null, lockHolder = null, unreleasedLocks = [], head = null, mergedCount = 0, reason }) {
  const short = (text) => String(text).replace(/\s+/g, " ").trim().slice(0, 200);
  const why = abort?.step ? ` at ${short(abort.step)}` : lockHolder ? `, lane lock held by ${short(lockHolder)}` : "";
  const ended = !status || status === "merged" ? `merged ${mergedCount}` : `ended ${status}${why} (merged ${mergedCount})`;
  const locks = unreleasedLocks.length > 0 ? `This run may still hold ${unreleasedLocks.map((l) => `the ${l.lock} #${l.seq} (release failed: ${short(l.error)})`).join(" and ")}.` : "This run holds no board lock.";
  const fix = Object.hasOwn(STOP_FIX, status || "") ? `${STOP_FIX[status]}, then ` : "";
  return [
    `pill-merge-train, lane ${lane}: the last batch ${ended}${head ? `; main head ${head}` : ""}.`,
    `${locks} A sibling lane's runner on this thread may hold its own.`,
    `Session rotated between batches (${reason}).`,
    `Next: ${fix}go on draining lane ${lane} of waves/merges.`,
  ].join(" ");
}

/**
 * Whether the hub refused a rotation for the note it carried: sent with the
 * hub's local key while a device is paired. The record refuses it (`note_held`,
 * DEVICE_ONLY in crates/record/src/reduce/direct.rs), and the hub's socket,
 * which `pill-hub cmd` goes through, puts it in its own words (`paired_refused`
 * in crates/hub/src/socket.rs): matched on what both say. The same rotation
 * with no note is taken.
 */
const refusedForLocalKey = (res) => res?.ok === false && /a device is already paired with this hub/i.test(String(res.error || ""));

/**
 * Whether the session of the thread running the train is due a rotation, and
 * (`autoRotate`, no dry run, none pending) asks for it: `context.used` at
 * `rotateOver` tokens, or the session `rotateAfterHours` old; 0 turns either
 * off. Called between batches, once this run has let go of its own locks
 * (`batch.unreleasedLocks` are those whose release failed, in this batch or
 * an earlier one of this process; a sibling lane's runner on the same thread
 * may hold its own). `batch` is the batch's summary, told in the handoff.
 * Where the hub's local key may not leave a handoff, the rotation is asked for
 * again without one, and `handoff_refused` is the hub's reason. Returns what
 * `summary.session` says, or null when there is nothing to look at (no thread
 * id, both marks off, a board that reads no threads). Never throws: a hub that
 * cannot be read or refuses is `error`.
 */
export function checkDrainerSession({ board, threadId, lane, batch = {}, rotateOver = DEFAULT_ROTATE_OVER, rotateAfterHours = DEFAULT_ROTATE_AFTER_HOURS, autoRotate = false, dryRun = false, now = Date.now(), log = () => {} }) {
  if (!THREAD_ID.test(threadId || "") || !(rotateOver > 0 || rotateAfterHours > 0) || typeof board?.readThread !== "function") return null;
  const session = { thread: threadId, context_used: null, session_age_hours: null, rotate_recommended: false, already_pending: false, rotated: false, reason: null };
  try {
    const row = board.readThread(threadId);
    // The record flattens a thread's rotation state into its row (proto rows.rs `Thread::rotation`); nested is read too.
    const startedAt = row?.session_started_at ?? row?.rotation?.session_started_at ?? row?.running_since ?? null;
    const ageMs = Number.isFinite(startedAt) ? now - startedAt : null;
    session.context_used = row?.context?.used ?? null;
    session.session_age_hours = ageMs === null ? null : Math.floor(ageMs / 36_000) / 100;
    session.already_pending = Boolean(row?.rotation_pending ?? row?.rotation?.rotation_pending);
    const overTokens = rotateOver > 0 && Number.isFinite(session.context_used) && session.context_used >= rotateOver;
    const overAge = rotateAfterHours > 0 && ageMs !== null && ageMs >= rotateAfterHours * 3_600_000;
    session.rotate_recommended = overTokens || overAge;
    if (!session.rotate_recommended) return session;
    session.reason = [overTokens && `context_used ${session.context_used} >= ${rotateOver}`, overAge && `session_age_hours ${session.session_age_hours} >= ${rotateAfterHours}`].filter(Boolean).join(", ");
    if (session.already_pending || !autoRotate || dryRun) return session;
    const { status, abort, lockHolder, unreleasedLocks, merged } = batch;
    const handoff = drainerHandoff({ lane, status, abort, lockHolder, unreleasedLocks, head: batch.head || batch.base, mergedCount: merged?.length, reason: session.reason });
    let res = board.rotateThread(threadId, { includeRecent: true, handoff });
    if (refusedForLocalKey(res)) {
      session.handoff_refused = res.error;
      log(`session of ${threadId}: the hub's local key may not leave a handoff; rotating without one`);
      res = board.rotateThread(threadId, { includeRecent: true });
    }
    session.rotated = res?.ok === true;
    if (!session.rotated) session.error = res?.error || "thread.rotate gave no answer";
  } catch (err) {
    session.error = err?.message || String(err);
  }
  if (session.error) log(`session of ${threadId}: ${session.error}`);
  return session;
}

// ---------------------------------------------------------------------------
// CLI

function main(argv) {
  let opts;
  try {
    opts = parseArgs(argv);
  } catch (err) {
    if (err instanceof UsageError) {
      process.stderr.write(`pill-merge-train: ${err.message}\n${USAGE}\n`);
      return 2;
    }
    throw err;
  }
  if (opts.help) {
    process.stdout.write(`${USAGE}\n`);
    return 0;
  }
  if (opts.selfTest) {
    const test = join(dirname(fileURLToPath(import.meta.url)), "tests", "pill-merge-train.test.mjs");
    return spawnSync(process.execPath, ["--test", test], { stdio: "inherit" }).status ?? 1;
  }
  const top = run("git", ["rev-parse", "--show-toplevel"], { cwd: opts.repo || process.cwd() });
  if (top.code !== 0) {
    process.stderr.write(`pill-merge-train: ${opts.repo || process.cwd()} is not a git repository\n`);
    return 1;
  }
  const repo = top.stdout.trim();
  if (opts.rosterGuard) return rosterGuardMain(opts, repo);
  const gitVersion = run("git", ["version"]).stdout.match(/(\d+)\.(\d+)/);
  if (gitVersion && (Number(gitVersion[1]) < 2 || (Number(gitVersion[1]) === 2 && Number(gitVersion[2]) < 38))) {
    process.stderr.write("pill-merge-train: needs git 2.38 or newer (merge-tree --write-tree)\n");
    return 1;
  }
  opts.logDir = resolve(opts.logDir || join(tmpdir(), "pill-merge-train", `${opts.lane}-${Date.now()}`));
  mkdirSync(opts.logDir, { recursive: true });
  const git = makeGit(repo);
  // One run id for the whole process: a lock release lost in one batch is the next batch's own lock (P2-B).
  opts.runId = opts.runId || newRunId();
  const log = (line) => process.stderr.write(`[merge-train ${opts.lane}${opts.dryRun ? " dry-run" : ""}] ${line}\n`);
  let board;
  try {
    board = opts.boardSnapshot ? new SnapshotBoard(opts.boardSnapshot) : new CliBoard({ transport: opts.transport });
  } catch (err) {
    if (!(err instanceof UsageError)) throw err;
    process.stderr.write(`pill-merge-train: ${err.message}\n`);
    return 2;
  }
  if (!opts.dryRun && opts.pushMode === "hub" && !board.hubGit) {
    process.stderr.write("pill-merge-train: --push-mode hub needs the thread's tool server (--transport mcp): pill-hub has no branch_push\n");
    return 2;
  }
  if (!opts.dryRun) log(`main is pushed ${pushesThroughHub(opts.pushMode, board, opts.remote) ? "through the hub (branch_publish, branch_push)" : "with git"}`);
  if (board instanceof CliBoard) log(`board: ${board.transport === "mcp" ? `the thread's tool server (PILL_TOOLS_AT ${board.env.PILL_TOOLS_AT})` : `pill-hub (${board.bin})`}`);
  if (board instanceof CliBoard && !board.hubGit) log("pill-hub fetches no handoff: a root published on the hub alone waits, unless its commit is here or on the remote (--transport mcp fetches it)");
  // The same failure again and again (red main, a dead registry, a broken generator) backs off instead of churning.
  // Lane C-leaf's answers on which lane C roots are leaf-only, kept between polls (keyed by reviewed commit and main).
  const leafCache = new Map();
  // This run's locks whose release failed, kept between polls: an idle batch lets go of nothing, and still says so.
  const unreleased = new Map();
  let lastFailure = null;
  let streak = 0;
  const backoff = (key) => {
    streak = key === lastFailure ? streak + 1 : 0;
    lastFailure = key;
    const ms = backoffMs(opts.interval * 1000, streak);
    log(`backing off ${Math.round(ms / 1000)}s`);
    sleepSync(ms);
  };
  for (;;) {
    let summary;
    try {
      summary = runBatch(opts, { git, board, log, leafCache, unreleased });
    } catch (err) {
      log(`failed: ${err.message}`);
      if (opts.once) return 1;
      backoff(`error:${err.message}`);
      continue;
    }
    // This run is done with its own locks (one it could not release is in summary.unreleasedLocks; a sibling
    // lane's runner may hold its own), and a rotation stops nothing running: the thread's session may be rotated.
    const session = checkDrainerSession({
      board,
      threadId: drainerThread(opts.holder),
      lane: opts.lane,
      batch: summary,
      rotateOver: opts.rotateOver,
      rotateAfterHours: opts.rotateAfterHours,
      autoRotate: opts.autoRotate,
      dryRun: opts.dryRun,
      log,
    });
    if (session) summary.session = session;
    process.stdout.write(`${opts.json ? JSON.stringify(summary) : humanSummary(summary)}\n`);
    const stopped = ["base-red", "infra-error", "main-busy", "ai-attribution"].includes(summary.status);
    if (opts.once || opts.dryRun) return stopped ? 1 : summary.status === "lock-busy" ? 3 : 0;
    if (stopped) backoff(`${summary.status}:${summary.abort?.step || ""}`);
    else {
      lastFailure = null;
      if (summary.status === "idle" || summary.status === "lock-busy") sleepSync(opts.interval * 1000);
    }
  }
}

/** What a stopped batch (BatchAbort, or the runner pre-flight) leaves: the one wording humanSummary and the log share. */
export const STOPPED_OUTCOME = "nothing pushed, every root not ejected back to ready";

/**
 * STOPPED_OUTCOME, and what stands of the `ejected` made earlier in the
 * batch, as humanSummary words them: ejected, or (a dry run) would be.
 */
export function stoppedOutcome(ejected, dryRun = false) {
  if (!ejected) return STOPPED_OUTCOME;
  if (dryRun) return `${STOPPED_OUTCOME} (${ejected} earlier in the batch would be ejected)`;
  return `${STOPPED_OUTCOME} (${ejected} ejected earlier in the batch ${ejected === 1 ? "stays" : "stay"} ejected)`;
}

/**
 * The head of an abort's tail worth printing without --json: an
 * `ai-attribution` stop's findings (the range, then one commit per line),
 * at most `max` lines and a count of the rest; nothing for other stops,
 * whose tail is a check's log (the log file has it).
 */
export function abortTailHead(abort, max = 10) {
  if (!abort || abort.status !== "ai-attribution" || !abort.tail) return [];
  const all = String(abort.tail).split("\n").filter(Boolean);
  const shown = all.slice(0, max);
  if (all.length > shown.length) shown.push(`(and ${all.length - shown.length} more)`);
  return shown;
}

export function humanSummary(s) {
  const lines = [`lane ${s.lane}: ${s.status}${s.base ? ` (base ${s.base.slice(0, 10)}${s.head ? ` -> head ${s.head.slice(0, 10)}` : ""})` : ""}`];
  if (s.locks) for (const [name, l] of Object.entries(s.locks)) lines.push(`  lock ${name} #${l.seq}: ${l.lock}${l.holder ? ` (${l.holder})` : ""}`);
  for (const m of s.merged) lines.push(`  ${s.dryRun ? "would merge" : "merged"} #${m.seq} ${m.branch} @ ${m.reviewed.slice(0, 10)} -> ${m.main_commit.slice(0, 10)}`);
  for (const e of s.ejected) lines.push(`  ${s.dryRun ? "would eject" : "ejected"} #${e.seq} ${e.branch} (${e.kind}): ${e.reason}${e.files.length ? ` [${e.files.join(", ")}]` : ""}`);
  for (const e of s.preflightEjected || []) lines.push(`  ${s.dryRun ? "pre-flight would eject" : "pre-flight ejected"} #${e.seq} ${e.branch}: ${e.reason} [${e.files.join(", ")}]`);
  if (s.batchCap) lines.push(`  batch capped at ${s.batchCap.size}: ${s.batchCap.reason}`);
  for (const k of s.skipped) lines.push(`  skipped #${k.seq} ${k.branch}: ${k.reason}`);
  for (const d of s.deferred || []) lines.push(`  waits #${d.seq} ${d.branch}: ${d.reason}`);
  if (s.unlaned?.length) lines.push(`  ready but no lane label (no lane takes these): ${s.unlaned.map((u) => `#${u.seq} ${u.branch}`).join(", ")}`);
  for (const n of s.notes || []) lines.push(`  note ${n}`);
  if (s.recovered?.length) lines.push(`  recovered (left merging by an earlier run): ${s.recovered.map((x) => `#${x}`).join(", ")}`);
  if (s.abort) {
    lines.push(`  stopped (${s.abort.status}) at ${s.abort.step || "?"}: ${stoppedOutcome(s.ejected.length, s.dryRun)}`);
    for (const line of abortTailHead(s.abort)) lines.push(`    ${line}`);
  }
  if (s.plan) lines.push(`  verification plan: ${s.plan.length ? s.plan.join("; ") : "(nothing to check)"}`);
  if (s.lockHolder) lines.push(`  lane lock held by ${s.lockHolder}`);
  for (const l of s.unreleasedLocks || []) lines.push(`  ${l.lock} #${l.seq} may still be held, its release failed: ${String(l.error).replace(/\s+/g, " ")}`);
  if (s.session?.rotate_recommended || s.session?.rotated) {
    const { thread, rotated, already_pending: pending, reason, error, handoff_refused: bare } = s.session;
    const said = rotated ? `rotation asked for${bare ? " without a handoff (the hub's local key may not leave one)" : ""}, its next turn starts fresh` : pending ? "rotation already pending" : "rotation recommended";
    lines.push(`  session ${thread}: ${said} (${reason})${error ? `; not rotated: ${String(error).replace(/\s+/g, " ")}` : ""}`);
  }
  return lines.join("\n");
}

/**
 * Whether `argv1` (the script node was asked to run) is this module, through
 * any symlink: node runs a module from its real path, so `/tmp/x.mjs` on
 * macOS is `/private/tmp/x.mjs` here. Compared by real path, by resolved path
 * when either cannot be read.
 */
export function isEntryPoint(argv1, moduleUrl = import.meta.url) {
  if (!argv1) return false;
  const self = fileURLToPath(moduleUrl);
  try {
    return realpathSync(argv1) === realpathSync(self);
  } catch {
    return resolve(argv1) === self;
  }
}

if (isEntryPoint(process.argv[1])) {
  process.exitCode = main(process.argv.slice(2));
}
