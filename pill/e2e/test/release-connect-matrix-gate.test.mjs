// The release connect-matrix gate: which changes run it (lib/integration-matrix/gate-paths.mjs) and the
// entrypoint's calls that run nothing (skip, dry run, bad calls, missing builds, an unsafe environment).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SKIP_MESSAGE, TRIGGER_PATHS, changedPaths, decide, main, matchTrigger, normalizePath, INERT, builtInCatalog, parseArgs, parseFileList, visibleBuiltIns } from "../lib/integration-matrix/gate-paths.mjs";
import { heldBack, trackOf, unifiedUnder } from "../lib/integration-matrix/catalog.mjs";
import { builtInHelpers } from "../lib/integration-matrix/probes.mjs";
import { UNWAIVABLE, checkDist, distDigest, expectedBuiltIns, gateReport, installersOf, isUnwaivable, judgeTier, parseWaivers, readBinManifest, receiptProblems, releaseManifest, stageBins, tier1Coverage, tierBreaches } from "../lib/integration-matrix/gate-verdict.mjs";
import { AT_REST, CELLS, CHALLENGE_MS, DRAWN_MS, OPTIONS_LOST, OPTIONS_MS, OPTIONS_TRIES, REST_FRAMES, STUB, UNANSWERED, blockedSince, challengeShown, challengeTimes, childOffers, chooseChild, coverageOf, gateBlocking, jobsOf, leftoverRecords, machineBlocked, manifests, markSent, markdown, mergeParts, optionsIn, optionsWait, refusalSettled, secretEcho, secretsTyped, shardOf, sheetOpened, syntheticSecret, uiPlan } from "../integration-connect-ui-matrix.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const GATE = resolve(here, "../scripts/release-connect-matrix-gate.sh");
const HELPER = resolve(here, "../lib/integration-matrix/gate-paths.mjs");
const VERDICT = resolve(here, "../lib/integration-matrix/gate-verdict.mjs");
const TIER1 = resolve(here, "../integration-connect-matrix.mjs");
const MACOS = resolve(here, "../scripts/integration-matrix-macos.sh");
const PILL = resolve(here, "../..");

/** Shell programs in `dir` that anyone may run: each only fails, or is `body`. */
const putBins = (dir, names, body = "exit 1") => {
  mkdirSync(dir, { recursive: true });
  for (const name of names) {
    writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`);
    chmodSync(join(dir, name), 0o755);
  }
};

/** A changed file under each trigger, as git names it from the repository's root. */
const TRIGGERED = [
  "pill/plugins/integrations/github/manifest.json",
  "pill/crates/hub/src/integrations.rs",
  "pill/crates/hub/src/integrations/catalog.rs",
  "pill/crates/hub/src/way_in.rs",
  "pill/crates/node/src/integrations.rs",
  "pill/crates/node/src/integrations/runner.rs",
  "pill/crates/node/src/integration_egress.rs",
  "pill/crates/node/src/integration_egress/w0.rs",
  "pill/crates/plugin/src/integration.rs",
  "pill/crates/plugin/src/installer.rs",
  "pill/crates/plugin/src/bin/pill-dropbox-sign.rs",
  "pill/crates/plugin/src/bin/pill-quickbooks.rs",
  "pill/crates/plugin/src/bin/pill-zoho-cliq.rs",
  "pill/crates/node/src/bin/pill-printenv.rs",
  "pill/crates/record/src/reduce/integrations.rs",
  "pill/client/app/src/settings/integrations/ConnectSheet.tsx",
  "pill/client/app/src/settings/Integrations.tsx",
  "pill/crates/proto/src/integrations.rs",
  "pill/crates/proto/src/integrations_exec.rs",
  "pill/crates/proto/src/features.rs",
  "pill/crates/hub/src/remote_mcp_oauth.rs",
  "pill/client/app/src/design/integrations.css",
  "pill/e2e/integration-connect-matrix.mjs",
  "pill/e2e/integration-connect-ui-matrix.mjs",
  "pill/e2e/lib/integration-matrix/verdict.mjs",
  "pill/e2e/lib/integration-matrix/known-waivers.txt",
  "pill/e2e/scripts/release-connect-matrix-gate.sh",
  "pill/scripts/release-connect-gate.sh",
  "pill/e2e/scripts/seatbelt-smoke.sh",
  "pill/e2e/scripts/integration-matrix-macos.sh",
  "pill/client/app/test/integrations-live-node.mjs",
];

/** The channels' programs, beside the built-in helpers' sources: they ship with the hub, and no tier runs one. */
const CHANNEL_SOURCES = ["pill-linq", "pill-photon", "pill-sendblue", "pill-telegram", "pill-whatsapp"].map((name) => `pill/crates/plugin/src/bin/${name}.rs`);

const UNRELATED = [
  ...CHANNEL_SOURCES,
  "README.md",
  "pill/docs/integrations.md",
  "pill/client/app/src/styles/theme.css",
  "pill/client/app/src/settings/General.tsx",
  "pill/crates/hub/src/runner.rs",
  "pill/crates/hub/src/way_out.rs",
  "pill/crates/node/src/integration_triggers.rs",
  "pill/crates/record/src/reduce/integration_sessions.rs",
  "pill/crates/plugin/src/manifest.rs",
  "pill/crates/plugin/src/bin/pill.rs",
  "pill/crates/plugin/src/bin/other.rs",
  "pill/crates/plugin/src/bin/pill-quickbooks.md",
  "pill/crates/plugin/src/bin/pill-quickbooks_rs",
  "pill/crates/plugin/src/bin/pill-x/notes.rs",
  "pill/crates/plugin/src/pill-quickbooks.rs",
  "pill/crates/shim/src/bin/pill-quickbooks.rs",
  "pill/plugins/harnesses/codex/manifest.json",
  "pill/crates/proto/src/lib.rs",
  "pill/crates/hub/src/remote_mcp.rs",
  "pill/client/app/src/design/base.css",
  "pill/e2e/hive-bench.mjs",
  "pill/e2e/lib/hub.mjs",
  "pill/e2e/scripts/integration-matrix-boat.sh",
  "crates/plugin-guard/src/lib.rs",
  "pill/plugins/integrationsx/readme.md",
];

test("every trigger path, and a file under or named for it, runs the gate", () => {
  for (const t of TRIGGER_PATHS) assert.equal(matchTrigger(t), t, t);
  for (const p of TRIGGERED) assert.ok(matchTrigger(p), `${p} should trigger`);
  // Each trigger is hit by at least one realistic change above.
  for (const t of TRIGGER_PATHS) assert.ok(TRIGGERED.some((p) => matchTrigger(p) === t), `no case for ${t}`);
});

test("every built-in helper's source runs the gate", () => {
  const helpers = [...builtInHelpers()];
  for (const helper of helpers) {
    const source = `crates/plugin/src/bin/${helper}.rs`;
    const trigger = `pill/${source}`;
    assert.ok(existsSync(join(PILL, source)), `${source} moved: the gate no longer sees ${helper} change`);
    assert.deepEqual(decide({ files: [`pill/${source}`] }).matched, [{ path: `pill/${source}`, trigger }]);
    assert.equal(matchTrigger(source), trigger, "from the inner pill/ folder");
  }
  // No other program there is one: a helper the node drops leaves no trigger behind.
  const bin = "pill/crates/plugin/src/bin/";
  assert.deepEqual(TRIGGER_PATHS.filter((t) => t.startsWith(bin)).sort(), helpers.map((h) => `${bin}${h}.rs`).sort());
});

test("a channel's program, or any other beside the helpers, skips", () => {
  const helpers = builtInHelpers();
  const others = readdirSync(join(PILL, "crates/plugin/src/bin")).filter((f) => !helpers.has(f.replace(/\.rs$/, ""))).map((f) => `pill/crates/plugin/src/bin/${f}`);
  for (const source of CHANNEL_SOURCES) assert.ok(others.includes(source), `${source} moved, or is a built-in helper now`);
  for (const source of others) assert.equal(matchTrigger(source), null, `${source} should not trigger`);
  assert.equal(decide({ files: others }).run, false);
});

test("a change to the macOS matrix script, which runs the smoke and sets exit code 4, runs the gate", () => {
  assert.equal(matchTrigger("pill/e2e/scripts/integration-matrix-macos.sh"), "pill/e2e/scripts/integration-matrix-macos.sh");
  assert.equal(decide({ files: ["pill/e2e/scripts/integration-matrix-macos.sh"] }).run, true);
});

test("node confinement code is named in the decision, other integration code is not", () => {
  const held = ["pill/crates/node/src/integration_egress.rs", "pill/crates/node/src/integration_egress/w0.rs", "pill/crates/node/src/integrations/imagemagick_policy.rs", "pill/crates/node/src/integrations/imagemagick-policy.xml"];
  for (const p of held) assert.ok(matchTrigger(p), `${p} should trigger`);
  assert.deepEqual(decide({ files: [...held, ...UNRELATED, "pill/crates/hub/src/integrations.rs", "pill/plugins/integrations/imagemagick/AUDIT.md"] }).confinement, held);
  assert.deepEqual(decide({ files: ["crates/node/src/integration_egress.rs"] }).confinement, ["pill/crates/node/src/integration_egress.rs"], "an inner-folder path too");
  assert.deepEqual(decide({ files: UNRELATED, force: true }).confinement, []);
});

test("docs, styles and other code skip cleanly", () => {
  for (const p of UNRELATED) assert.equal(matchTrigger(p), null, `${p} should not trigger`);
  const d = decide({ files: UNRELATED });
  assert.equal(d.run, false);
  assert.equal(d.reason, SKIP_MESSAGE);
  assert.equal(d.reason, "skip: no integration/auth/setup-sheet/node-runner changes");
  assert.deepEqual(d.matched, []);
  assert.deepEqual(decide({ files: [] }).run, false);
});

test("--force runs whatever changed", () => {
  assert.equal(decide({ files: UNRELATED, force: true }).run, true);
  assert.equal(decide({ files: [], force: true }).reason, "forced");
  const mixed = decide({ files: [...UNRELATED, TRIGGERED[0]] });
  assert.equal(mixed.run, true);
  assert.deepEqual(mixed.matched, [{ path: TRIGGERED[0], trigger: "pill/plugins/integrations" }]);
});

test("paths are read from the repository's root, inner-folder and ./ paths too", () => {
  assert.equal(normalizePath("./crates/hub/src/way_in.rs"), "pill/crates/hub/src/way_in.rs");
  assert.equal(normalizePath("pill\\plugins\\integrations\\x.json"), "pill/plugins/integrations/x.json");
  assert.equal(normalizePath('"pill/crates/hub/src/way_in.rs"'), "pill/crates/hub/src/way_in.rs");
  assert.equal(normalizePath("  "), "");
  assert.equal(matchTrigger("plugins/integrations/linear/manifest.json"), "pill/plugins/integrations");
  assert.equal(matchTrigger("PILL/CRATES/HUB/SRC/WAY_IN.RS"), "pill/crates/hub/src/way_in.rs");
  assert.deepEqual(parseFileList("a\n# note\n\nb,c\0d\r\n"), ["a", "b", "c", "d"]);
});

test("git diff --name-status lines count by their paths, both of a rename", () => {
  assert.equal(normalizePath("M\tpill/crates/hub/src/integrations.rs"), "pill/crates/hub/src/integrations.rs");
  assert.equal(normalizePath("R100\tpill/a.rs\tpill/b.rs"), "pill/b.rs");
  assert.deepEqual(parseFileList("M\tpill/a.rs\nR087\tpill/crates/hub/src/way_in.rs\tpill/crates/hub/src/way_out.rs\nD\tpill/c.rs\n"), ["pill/a.rs", "pill/crates/hub/src/way_in.rs", "pill/crates/hub/src/way_out.rs", "pill/c.rs"]);
  assert.equal(main(["--stdin"], { stdinText: "M\tpill/crates/hub/src/integrations.rs\n" }).run, true);
  // Moved off a trigger path: still a change to it.
  assert.equal(main(["--stdin"], { stdinText: "R100\tpill/crates/hub/src/way_in.rs\tpill/crates/hub/src/entry.rs\n" }).run, true);
  assert.equal(main(["--stdin"], { stdinText: "M\tREADME.md\nA\tpill/docs/x.md\n" }).run, false);
  assert.equal(decide({ files: ["a", "./a", "pill/a"] }).files, 1);
});

test("helper flags", () => {
  assert.throws(() => parseArgs([]), /give --changed-paths/);
  assert.throws(() => parseArgs(["--nope"]), /unknown flag/);
  assert.throws(() => parseArgs(["--files"]), /needs a value/);
  assert.deepEqual(parseArgs(["--files=a,b", "--files", "c"]).files, ["a", "b", "c"]);
  assert.equal(parseArgs(["--force"]).force, true);
  assert.equal(main(["--stdin"], { stdinText: "pill/crates/hub/src/way_in.rs\n" }).run, true);
  assert.equal(main(["--stdin"], { stdinText: "README.md\n" }).run, false);
  assert.throws(() => changedPaths("--output=/tmp/x"), /BASE\.\.HEAD/);
  assert.throws(() => changedPaths("main"), /BASE\.\.HEAD/);
});

const hasGit = spawnSync("git", ["--version"]).status === 0;

test("--changed-paths reads git's diff for the range", { skip: !hasGit && "no git" }, () => {
  const repo = mkdtempSync(join(tmpdir(), "gate-git-"));
  try {
    const git = (...a) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...a], { stdio: "pipe" }).toString().trim();
    git("init", "-q");
    writeFileSync(join(repo, "README.md"), "x\n");
    git("add", "-A");
    git("commit", "-qm", "base");
    const base = git("rev-parse", "HEAD");
    mkdirSync(join(repo, "pill/crates/hub/src"), { recursive: true });
    writeFileSync(join(repo, "pill/crates/hub/src/way_in.rs"), "// x\n");
    git("add", "-A");
    git("commit", "-qm", "way in");
    assert.deepEqual(changedPaths(`${base}..HEAD`, repo), ["pill/crates/hub/src/way_in.rs"]);
    const out = JSON.parse(execFileSync(process.execPath, [HELPER, "--changed-paths", `${base}..HEAD`, "--repo", repo]).toString());
    assert.equal(out.run, true);
    const docs = JSON.parse(execFileSync(process.execPath, [HELPER, "--changed-paths", `${base}~0..${base}`, "--repo", repo]).toString());
    assert.equal(docs.run, false);
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

// ------------------------------------------------------------------ the entrypoint

const gate = (args, { input, env } = {}) => {
  const r = spawnSync("bash", [GATE, ...args], { input, encoding: "utf8", env: { ...process.env, ...env }, timeout: 60_000 });
  return { code: r.status, out: r.stdout, err: r.stderr };
};

test("gate: unrelated changes skip with exit 0 and a passing gate.json", () => {
  const dir = mkdtempSync(join(tmpdir(), "gate-out-"));
  try {
    const r = gate(["--files", "README.md,pill/client/app/src/styles/theme.css", "--out", dir]);
    assert.equal(r.code, 0, r.err);
    assert.match(r.out, /^skip: no integration\/auth\/setup-sheet\/node-runner changes$/m);
    const j = JSON.parse(readFileSync(join(dir, "gate.json"), "utf8"));
    assert.equal(j.pass, true);
    assert.equal(j.decision.run, false);
    const s = gate(["--stdin"], { input: "pill/docs/a.md\npill/README.md\n" });
    assert.equal(s.code, 0, s.err);
    assert.match(s.out, /^skip: /m);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gate: a trigger path (or --force) plans both tiers against the isolated harnesses", () => {
  const r = gate(["--files", "pill/crates/hub/src/way_in.rs", "--dry-run", "--only", "github,linear", "--os", "linux"]);
  assert.equal(r.code, 0, r.err);
  assert.match(r.out, /^tier1: node \S+integration-connect-matrix\.mjs --gate --tier 1 .*--os linux --only github,linear$/m);
  assert.match(r.out, /^tier2: node \S+integration-connect-ui-matrix\.mjs --gate .*--only github,linear$/m);
  assert.doesNotMatch(r.out, /pill\.tail/);
  const f = gate(["--files", "README.md", "--force", "--dry-run", "--tier1-only"]);
  assert.equal(f.code, 0, f.err);
  assert.match(f.out, /"reason":"forced"/);
  assert.match(f.out, /^tier1: /m);
  assert.doesNotMatch(f.out, /^tier2: /m);
  const t2 = gate(["--stdin", "--dry-run", "--tier2-only"], { input: "pill/plugins/integrations/exa/manifest.json\n" });
  assert.equal(t2.code, 0, t2.err);
  assert.doesNotMatch(t2.out, /^tier1: /m);
  assert.match(t2.out, /^tier2: /m);
});

test("gate: bad calls exit 2", () => {
  assert.equal(gate([]).code, 2);
  assert.equal(gate(["--force", "--tier1-only", "--tier2-only"]).code, 2);
  assert.equal(gate(["--force", "--os", "windows"]).code, 2);
  assert.equal(gate(["--force", "--os=windows"]).code, 2);
  assert.equal(gate(["--nope"]).code, 2);
  assert.equal(gate(["--changed-paths", "not-a-range"]).code, 2);
  const h = gate(["--help"]);
  assert.equal(h.code, 0);
  assert.match(h.out, /--changed-paths BASE\.\.HEAD/);
});

test("gate: a triggered run with nothing built fails closed (exit 3), never a pass", () => {
  const dir = mkdtempSync(join(tmpdir(), "gate-out-"));
  try {
    const r = gate(["--force", "--tier1-only", "--bin-dir", join(dir, "no-bins"), "--out", join(dir, "out")]);
    assert.equal(r.code, 3, r.err);
    assert.match(r.err, /missing .*\n.*tier1: .*pill-hub/);
    assert.equal(JSON.parse(readFileSync(join(dir, "out", "gate.json"), "utf8")).pass, false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gate: without --build, a built-in helper missing beside pill-node is exit 3 and named, never a run", () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "gate-helpers-")));
  try {
    const bins = join(dir, "bin");
    const helpers = [...builtInHelpers(), "pill-printenv"];
    const run = () => {
      const r = gate(["--force", "--tier1-only", "--os", "linux", "--only", "github", "--bin-dir", bins, "--out", join(dir, "out")]);
      return { ...r, missing: [...r.err.matchAll(/^ {2}tier1: (.*)$/gm)].map((m) => m[1]) };
    };
    putBins(bins, ["pill-hub", "pill-node", ...helpers]);
    const ran = run();
    assert.deepEqual([ran.code, ran.missing, existsSync(join(dir, "out", "tier1.log"))], [3, [], true], "nothing missing: tier 1 runs (and its stub hub crashes it)");
    for (const helper of helpers) {
      rmSync(join(bins, helper));
      const gone = run();
      assert.deepEqual([gone.code, gone.missing], [3, [join(bins, helper)]], gone.err);
      assert.match(JSON.parse(readFileSync(join(dir, "out", "gate.json"), "utf8")).error, new RegExp(`missing build outputs: .*${helper}`));
      assert.equal(existsSync(join(dir, "out", "tier1.log")), false);
      writeFileSync(join(bins, helper), "", { mode: 0o644 });
      assert.deepEqual(run().missing, [join(bins, helper)], "a file nobody may run");
      // A folder has execute bits, yet is no program.
      rmSync(join(bins, helper));
      mkdirSync(join(bins, helper), { mode: 0o755 });
      const folder = run();
      assert.deepEqual([folder.code, folder.missing], [3, [join(bins, helper)]], "a folder of its name");
      rmSync(join(bins, helper), { recursive: true });
      putBins(bins, [helper]);
    }
    // A linked pill-node: the node looks beside the real one.
    const real = join(dir, "real");
    mkdirSync(real);
    renameSync(join(bins, "pill-node"), join(real, "pill-node"));
    symlinkSync(join(real, "pill-node"), join(bins, "pill-node"));
    assert.deepEqual(run().missing, helpers.map((h) => join(real, h)));
    putBins(real, helpers);
    assert.deepEqual([run().missing, existsSync(join(dir, "out", "tier1.log"))], [[], true]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gate: hub settings are dropped and anything still naming pill.tail is refused before a run", () => {
  const dir = mkdtempSync(join(tmpdir(), "gate-env-"));
  try {
    const bins = join(dir, "bin");
    mkdirSync(bins);
    for (const b of ["pill-hub", "pill-node"]) {
      writeFileSync(join(bins, b), "#!/bin/sh\necho ran >>\"$0.ran\"\nexit 0\n");
      chmodSync(join(bins, b), 0o755);
    }
    const r = gate(["--force", "--tier1-only", "--bin-dir", bins, "--out", join(dir, "out")], { env: { PILL_HUB_URL: "https://pill.tail", PILL_DEMO_HUB_ENV: "{}", SOME_REMOTE: "https://pill.tail/x" } });
    assert.equal(r.code, 2, r.err);
    assert.match(r.err, /dropping PILL_HUB_URL/);
    assert.match(r.err, /dropping PILL_DEMO_HUB_ENV/);
    assert.match(r.err, /refusing: the environment still names pill\.tail \(SOME_REMOTE \)/);
    assert.throws(() => readFileSync(join(bins, "pill-hub.ran")), /ENOENT/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ------------------------------------------------------------------ waivers and the verdict

const t1Report = (breaches) => ({ gate: { breaches } });
const t2Report = (records, cells = [{ cell: "desktop-dark" }]) => ({ cells, records });

test("waiver files: id:kind lines, # comments, a bad line refused", () => {
  assert.deepEqual([...parseWaivers("# known before 0.9\ngithub:install_asset_404  # vendor 404\n\nnotion:phantom-row-end\nlinear:stuck-disabled\n")], ["github:install_asset_404", "notion:phantom-row-end", "linear:stuck-disabled"]);
  assert.throws(() => parseWaivers("ok:kind\n*:phantom-row-end\n"), /line 2: .*\* in its id/);
  assert.equal(parseWaivers("").size, 0);
  assert.throws(() => parseWaivers("github install_asset_404\n"), /line 1/);
  assert.throws(() => parseWaivers("ok:kind\n-x:y\n"), /line 2/);
});

test("a tier's breaches: Tier 1 from its gate, Tier 2 every P1 plus harness and raw-error; a failed cell is unwaivable", () => {
  assert.deepEqual(tierBreaches("tier1", t1Report([{ id: "a", kind: "install_asset_404", severity: "P1" }])).breaches, [{ id: "a", kind: "install_asset_404", severity: "P1" }]);
  assert.match(tierBreaches("tier1", {}).unwaivable[0], /no gate section/);
  assert.match(tierBreaches("tier2", null).unwaivable[0], /could not be read/);
  const recs = [{ id: "x", cell: "phone-light", findings: [{ sev: "P1", code: "stuck-disabled" }, { sev: "P2", code: "raw-error" }, { sev: "P2", code: "harness" }, { sev: "P2", code: "error-silent" }] }];
  assert.deepEqual(gateBlocking(recs).map((b) => b.code), ["stuck-disabled", "raw-error", "harness"]);
  const t2 = tierBreaches("tier2", t2Report(recs, [{ cell: "phone-light" }, { cell: "ipad-dark", error: "the worker exited 137" }]));
  assert.equal(t2.breaches.length, 3);
  assert.match(t2.unwaivable[0], /ipad-dark could not run: the worker exited 137/);
});

test("judging a tier: waived breaches pass (exit 0 at the gate), a new one or a crash fails", () => {
  const w = new Set(["a:install_asset_404", "x:raw-error"]);
  const waived = judgeTier("tier1", 1, t1Report([{ id: "a", kind: "install_asset_404" }, { id: "a", kind: "install_asset_404" }]), w);
  assert.equal(waived.pass, true);
  assert.deepEqual(waived.waived.map((g) => [g.key, g.count]), [["a:install_asset_404", 2]]);
  const fresh = judgeTier("tier1", 1, t1Report([{ id: "a", kind: "install_asset_404" }, { id: "b", kind: "phantom_connected_test" }]), w);
  assert.equal(fresh.pass, false);
  assert.deepEqual(fresh.new_breaches.map((g) => g.key), ["b:phantom_connected_test"]);
  assert.equal(judgeTier("tier1", 2, null, w).pass, false);
  assert.equal(judgeTier("tier1", 1, t1Report([]), w).pass, false, "exit 1 with nothing named is not a pass");
  assert.equal(judgeTier("tier1", 0, null, w).pass, true);
  const cellDied = judgeTier("tier2", 1, t2Report([{ id: "x", cell: "c", findings: [{ sev: "P2", code: "raw-error" }] }], [{ cell: "c", error: "exited 1" }]), w);
  assert.equal(cellDied.pass, false, "a failed cell is never waived");
  const g = gateReport({ decision: { run: true }, out: "/o", tier1: 1, reports: { tier1: t1Report([{ id: "a", kind: "install_asset_404" }]) }, waivers: new Set(["a:install_asset_404", "z:unused"]) });
  assert.equal(g.pass, true);
  assert.deepEqual(g.unused_waivers, ["z:unused"]);
  assert.equal(gateReport({ decision: { run: true }, out: "/o" }).pass, false, "a run with no tier is no pass");
  assert.equal(gateReport({ decision: { run: false }, out: "/o" }).pass, true);
  assert.equal(gateReport({ decision: { run: true }, out: "/o", error: "build failed (exit 101)" }).pass, false);
});

test("gate-verdict CLI: waived → exit 0, new → exit 1, gate.json escaped and complete", () => {
  const dir = mkdtempSync(join(tmpdir(), 'gate "out" '));
  try {
    writeFileSync(join(dir, "tier1.json"), JSON.stringify(t1Report([{ id: "a", kind: "install_asset_404", severity: "P1" }])));
    writeFileSync(join(dir, "tier2.json"), JSON.stringify(t2Report([{ id: "x", cell: "desktop-dark", findings: [{ sev: "P1", code: "stuck-disabled" }] }])));
    const waivers = join(dir, "waivers.txt");
    writeFileSync(waivers, "a:install_asset_404\nx:stuck-disabled\n");
    const run = (...extra) => spawnSync(process.execPath, [VERDICT, "--out", dir, "--decision", JSON.stringify({ run: true, reason: "forced" }), "--tier1", "1", "--tier2", "1", ...extra], { encoding: "utf8" });
    const ok = run("--known-waivers", waivers);
    assert.equal(ok.status, 0, ok.stderr);
    let j = JSON.parse(readFileSync(join(dir, "gate.json"), "utf8"));
    assert.equal(j.pass, true);
    assert.equal(j.out, dir);
    assert.deepEqual(j.waived.map((w) => `${w.tier} ${w.key}`), ["tier1 a:install_asset_404", "tier2 x:stuck-disabled"]);
    assert.deepEqual(j.new_breaches, []);
    const none = run();
    assert.equal(none.status, 1);
    j = JSON.parse(readFileSync(join(dir, "gate.json"), "utf8"));
    assert.equal(j.pass, false);
    assert.equal(j.new_breaches.length, 2);
    assert.match(none.stderr, /new: tier1 a:install_asset_404/);
    writeFileSync(waivers, "a:install_asset_404\n");
    const partly = run("--known-waivers", waivers);
    assert.equal(partly.status, 1);
    assert.deepEqual(JSON.parse(readFileSync(join(dir, "gate.json"), "utf8")).new_breaches.map((b) => b.key), ["x:stuck-disabled"]);
    assert.equal(spawnSync(process.execPath, [VERDICT, "--check-waivers", join(dir, "nope.txt")]).status, 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a check that did not run is never waived: the file is refused (exit 2) and judgeTier never subtracts it", () => {
  assert.deepEqual([...UNWAIVABLE].sort(), ["harness", "harness_crash", "profile_row_unreadable", "rows-unreadable"]);
  for (const k of UNWAIVABLE) {
    assert.equal(isUnwaivable(k), true);
    assert.throws(() => parseWaivers(`# known\nok:install_asset_404\nx:${k}\n`), new RegExp(`line 3: "${k}" says a check did not run`));
    assert.throws(() => parseWaivers(`*:${k}\n`), /line 1/);
  }
  assert.equal(isUnwaivable("harness-ish"), false);
  assert.equal(parseWaivers("x:harness-ish\n").size, 1, "only the exact code is unwaivable");
  const dir = mkdtempSync(join(tmpdir(), "gate-unw-"));
  try {
    for (const k of UNWAIVABLE) {
      const f = join(dir, `${k}.txt`);
      writeFileSync(f, `a:install_asset_404\nx:${k}\n`);
      const r = spawnSync(process.execPath, [VERDICT, "--check-waivers", f], { encoding: "utf8" });
      assert.equal(r.status, 2, `${k}: ${r.stdout}${r.stderr}`);
      assert.match(r.stderr, /never waived/);
      assert.equal(gate(["--force", "--dry-run", "--known-waivers", f]).code, 2, `${k}: the gate refuses the file too`);
    }
    const good = join(dir, "good.txt");
    writeFileSync(good, "# literal ids only\nnotion:phantom-row-end\na:install_asset_404\n");
    assert.equal(spawnSync(process.execPath, [VERDICT, "--check-waivers", good]).status, 0);
    // `*` in an id waives nothing (no glob; only rows-unreadable, never waived, is recorded under `*`): refused.
    const star = join(dir, "star.txt");
    writeFileSync(star, "a:install_asset_404\n*:phantom-row-end\n");
    const r = spawnSync(process.execPath, [VERDICT, "--check-waivers", star], { encoding: "utf8" });
    assert.equal(r.status, 2, `${r.stdout}${r.stderr}`);
    assert.match(r.stderr, /line 2: .*\* in its id/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  // Even a set of keys built by hand never subtracts them.
  const all = new Set(["a:harness_crash", "a:profile_row_unreadable", "x:harness", "*:rows-unreadable", "a:install_asset_404"]);
  const t1 = judgeTier("tier1", 1, t1Report([{ id: "a", kind: "harness_crash" }, { id: "a", kind: "profile_row_unreadable" }, { id: "a", kind: "install_asset_404" }]), all);
  assert.equal(t1.pass, false);
  assert.deepEqual(t1.waived.map((g) => g.key), ["a:install_asset_404"]);
  assert.deepEqual(t1.new_breaches.map((g) => g.key), ["a:harness_crash", "a:profile_row_unreadable"]);
  const t2 = judgeTier("tier2", 1, t2Report([{ id: "x", cell: "c", findings: [{ sev: "P2", code: "harness" }] }, { id: "*", cell: "c", findings: [{ sev: "P1", code: "rows-unreadable" }] }]), all);
  assert.equal(t2.pass, false);
  assert.deepEqual(t2.waived, []);
  assert.deepEqual(t2.new_breaches.map((g) => g.key), ["*:rows-unreadable", "x:harness"]);
});

test("Tier 2: phantom-row-end is one breach per leftover id, waived per id, never by a `*` line", () => {
  const recs = ["notion", "linear"].map((id) => ({ id, cell: "desktop-dark", phase: "end", findings: [{ sev: "P1", code: "phantom-row-end" }] }));
  assert.deepEqual(gateBlocking(recs).map((b) => `${b.id}:${b.code}`), ["notion:phantom-row-end", "linear:phantom-row-end"]);
  const one = judgeTier("tier2", 1, t2Report(recs), new Set(["notion:phantom-row-end"]));
  assert.equal(one.pass, false);
  assert.deepEqual(one.new_breaches.map((g) => g.key), ["linear:phantom-row-end"]);
  for (const line of ["*:phantom-row-end", "no*tion:phantom-row-end", "notion*:phantom-row-end", "*.x:install_asset_404"]) assert.throws(() => parseWaivers(`${line}\n`), /line 1: .*\* in its id/, line);
  // A `*` in the kind is no id: the generic shape check refuses it.
  assert.throws(() => parseWaivers("notion:*\n"), /line 1: .* is not id:kind/);
  // Even a set built by hand with a `*` key never subtracts every id.
  const star = judgeTier("tier2", 1, t2Report(recs), new Set(["*:phantom-row-end"]));
  assert.equal(star.pass, false, "`*` is never a glob");
  assert.equal(star.new_breaches.length, 2);
  assert.equal(judgeTier("tier2", 1, t2Report(recs), parseWaivers("notion:phantom-row-end\nlinear:phantom-row-end\n")).pass, true);
});

test("Tier 2: an instant add is excused only with no machine call held, refused or unanswered since its press-through began", () => {
  const sent = [
    { name: "integration.install", step: "", held: true },
    { name: "integration.profile_secrets_status", step: "" },
    { name: "integration.connect", step: "" },
  ];
  const read = (list, gen = "g1") => ({ gen, sent: list });
  const at = (n, gen = "g1") => ({ gen, n });
  assert.deepEqual(blockedSince(read(sent), at(0)), ["install(held)"]);
  assert.deepEqual(blockedSince(read(sent), at(1)), [], "calls before the press-through began are not its own");
  assert.deepEqual(blockedSince(read([...sent, { name: "integration.owner_step", step: "probe", refused: "no such host" }]), at(1)), ["owner_step:probe(refused)"]);
  // A keyless hosted server (coingecko, kiwi) makes no machine call at all.
  assert.deepEqual(blockedSince(read([{ name: "integration.connect" }, { name: "integration.profile_add" }]), at(0)), []);
  // Fails closed: no `__um` (null), a read that is not one, or a list that is not one.
  assert.deepEqual(blockedSince(undefined, at(3)), ["__um.sent unreadable"]);
  assert.deepEqual(blockedSince(null, at(0)), ["__um.sent unreadable"], "a page with no __um is never a clean empty list");
  assert.deepEqual(blockedSince(sent, at(0)), ["__um.sent unreadable"], "a bare list carries no install: unreadable");
  assert.deepEqual(blockedSince({ gen: "g1", sent: null }, at(0)), ["__um.sent unreadable"]);
  // A mark past its end, or one taken on another install (the page reloaded, the STUB began a new list), is a reset.
  assert.deepEqual(blockedSince(read([]), at(3)), ["__um.sent was reset"]);
  assert.deepEqual(blockedSince(read(sent), at(4)), ["__um.sent was reset"]);
  assert.deepEqual(blockedSince(read(sent, "g2"), at(1)), ["__um.sent was reset"], "a reloaded list grown back past the mark");
  assert.deepEqual(blockedSince(read(sent, "g2"), at(0)), ["__um.sent was reset"], "even from 0");
  assert.deepEqual(blockedSince(read(sent, ""), at(1)), ["__um.sent was reset"], "an install with no gen is not the mark's");
  assert.deepEqual(blockedSince(read(sent), at(3)), [], "a mark at the end is a pass with no call yet");
  // A mark with no install (it could not be read): from its n on any list, over-reporting rather than hiding.
  assert.deepEqual(blockedSince(read(sent, "g2"), { gen: "", n: 0 }), ["install(held)"]);
  assert.deepEqual(blockedSince(read(sent)), ["install(held)"], "no mark reads from 0");
});

test("Tier 2 --real: a machine call counts until the real node answers it ok; refused or unanswered ones block", () => {
  const real = [
    { name: "integration.connect", refused: "" },
    { name: "integration.profile_add", refused: "" },
    { name: "integration.install", step: "", refused: "" },
    { name: "integration.profile_test", step: "probe", refused: "e2e-secret is not a valid key" },
    { name: "integration.owner_step", step: "probe", refused: UNANSWERED },
  ];
  const read = { gen: "g", sent: real };
  assert.deepEqual(blockedSince(read, { gen: "g", n: 0 }), ["profile_test:probe(refused)", "owner_step:probe(unanswered)"]);
  assert.deepEqual(blockedSince({ gen: "g", sent: real.slice(0, 3) }, { gen: "g", n: 0 }), [], "a real install answered ok, and a keyless hosted add, block nothing");
});

/** The STUB in a fake page: its Worker wrapper, a worker that answers only what it is told to. */
function stubPage() {
  const sent = [];
  class FakeWorker {
    constructor() { this.ls = []; }
    addEventListener(type, fn) { if (type === "message") this.ls.push(fn); }
    set onmessage(fn) { this.ls.push(fn); }
    get onmessage() { return null; }
    dispatchEvent(ev) { for (const fn of this.ls) fn(ev); return true; }
    postMessage(m) { sent.push(m); }
  }
  class MessageEvent { constructor(type, init) { this.type = type; this.data = init?.data; } }
  const g = { Worker: FakeWorker, location: { origin: "http://127.0.0.1" }, window: {}, MessageEvent };
  g.globalThis = g;
  new Function("globalThis", "window", "location", "MessageEvent", "setTimeout", `with (globalThis) { ${STUB({})} }`)(g, g.window, g.location, MessageEvent, (fn) => fn());
  const w = new g.Worker("x");
  const got = [];
  w.addEventListener("message", (ev) => got.push(ev.data));
  const answer = (id, ok, reason = "") => w.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: ok ? { id, ok: true, rev: 1 } : { id, ok: false, reason } } }));
  const raw = (data) => w.dispatchEvent(new MessageEvent("message", { data }));
  return { g, w, sent, got, answer, raw, um: g.__um };
}

test("Tier 2 STUB: a new gen every install; in real mode each machine call is matched to its answer by id", () => {
  const a = stubPage();
  const b = stubPage();
  assert.match(a.um.gen, /^[0-9a-z]+-[0-9a-z]+$/);
  assert.notEqual(a.um.gen, b.um.gen, "a reload (a new install) is a new gen");
  const { um, w, sent, answer } = a;
  um.mode = "real";
  w.postMessage({ op: "cmd", id: 1, name: "integration.install", args: {} });
  w.postMessage({ op: "cmd", id: 2, name: "integration.profile_test", args: { step: "probe" } });
  w.postMessage({ op: "cmd", id: 3, name: "integration.owner_step", args: { step: "probe" } });
  w.postMessage({ op: "cmd", id: 4, name: "integration.owner_step_cancel", args: {} });
  w.postMessage({ op: "cmd", id: 5, name: "integration.connect", args: {} });
  assert.equal(sent.length, 5, "real mode lets every call through to the worker");
  answer(1, true);
  answer(2, false, "its test failed: 401 Unauthorized, the key e2e-secret-0-abc is not valid for this account");
  answer(4, false, "no such session");
  answer(5, true);
  answer(99, false, "someone else's answer");
  const blocked = blockedSince({ gen: um.gen, sent: um.sent }, { gen: um.gen, n: 0 });
  assert.deepEqual(blocked, ["profile_test:probe(refused)", "owner_step:probe(unanswered)"]);
  assert.equal(um.sent[1].refused.length, 40, "a refusal's reason is kept short");
  assert.equal(um.sent[3].refused, undefined, "a cancel is never counted, refused or not");
  // Stubbed modes answer in the page and never wait on the worker.
  um.mode = "fail";
  um.reason = "nope";
  w.postMessage({ op: "cmd", id: 6, name: "integration.install", args: {} });
  assert.equal(sent.length, 5);
  assert.equal(um.sent.at(-1).refused, "nope");
});

test("Tier 2 STUB --real: a command the hub took whose machine said no (output.ok false) is refused, not settled", () => {
  const { um, w, raw } = stubPage();
  um.mode = "real";
  const ids = ["integration.profile_test", "integration.install", "integration.owner_step", "integration.profile_test", "integration.install", "integration.profile_test"];
  ids.forEach((name, i) => w.postMessage({ op: "cmd", id: i + 1, name, args: { step: "probe" } }));
  // Taken by the hub, failed on the machine: each blocks, with the machine's own words.
  raw({ op: "answer", answer: { id: 1, ok: true, rev: 2, output: { kind: "integration_tested", ok: false, error: "401 Unauthorized: invalid key" } } });
  raw({ op: "answer", answer: { id: 2, ok: true, rev: 2, output: { kind: "integration_installed", ok: false, installed: false, error: { code: "asset_404" } } } });
  raw({ op: "answer", answer: { id: 3, ok: true, rev: 2, output: { kind: "integration_owner_step", ok: false, stdout: "", stderr: "", exit_code: 1 } } });
  // Taken and ok (or no `ok` in its output): settled.
  raw({ op: "answer", answer: { id: 4, ok: true, rev: 2, output: { kind: "integration_tested", ok: true } } });
  raw({ op: "answer", answer: { id: 5, ok: true, rev: 2, output: { kind: "integration_installed", installed: true } } });
  // A patch that throws (the Studio server read as Linux, a field that cannot be read) never skips the settling.
  um.studio = "nod_studio";
  um.studioOs = "linux";
  raw({ op: "answer", answer: { id: 6, ok: true, rev: 2, output: { kind: "integration_tested", ok: true } }, get boom() { throw new Error("unreadable"); } });
  assert.equal(um.sent[0].refused, "401 Unauthorized: invalid key");
  assert.equal(um.sent[1].refused, '{"code":"asset_404"}');
  assert.equal(um.sent[2].refused, "refused", "no reason given: still refused");
  assert.equal(um.sent[3].refused, undefined);
  assert.equal(um.sent[4].refused, undefined);
  assert.equal(um.sent[5].refused, undefined, "settled though the patch threw");
  assert.deepEqual(blockedSince({ gen: um.gen, sent: um.sent }, { gen: um.gen, n: 0 }), ["profile_test:probe(refused)", "install:probe(refused)", "owner_step:probe(refused)"]);
});

test("Tier 2 markSent/machineBlocked: a failed or missing read counts as blocked, a failed mark reads from 0", async () => {
  const appOf = (...answers) => {
    let n = 0;
    return {
      calls: () => n,
      run: async () => {
        const a = answers[Math.min(n++, answers.length - 1)];
        if (a instanceof Error) throw a;
        return a;
      },
    };
  };
  const held = { name: "integration.install", step: "", held: true, refused: "" };
  const ok = { name: "integration.connect", step: "", held: false, refused: "" };
  // A good mark: only the calls after it are the pass's own.
  const rec = {};
  const app = appOf({ gen: "g", n: 1 }, { gen: "g", sent: [held, ok] });
  await markSent(app, rec);
  assert.deepEqual(await machineBlocked(app, rec), []);
  // (a) the read throws, or the page has no __um (null): blocked.
  const unread = {};
  const down = appOf({ gen: "g", n: 0 }, new Error("Runtime.evaluate: Target closed"));
  await markSent(down, unread);
  assert.deepEqual(await machineBlocked(down, unread), ["__um.sent unreadable"]);
  const gone = {};
  const bare = appOf({ gen: "g", n: 0 }, null);
  await markSent(bare, gone);
  assert.deepEqual(await machineBlocked(bare, gone), ["__um.sent unreadable"]);
  // (b) the mark throws, or there was no __um to mark: read from 0, so a held call before the real mark still counts
  // (over-reports, never hides).
  const unmarked = {};
  const flaky = appOf(new Error("Runtime.evaluate: Execution context was destroyed"), { gen: "g", sent: [held, ok] });
  await markSent(flaky, unmarked);
  assert.deepEqual(await machineBlocked(flaky, unmarked), ["install(held)"]);
  assert.equal(flaky.calls(), 2);
  const early = {};
  await markSent(appOf(null), early);
  assert.deepEqual(await machineBlocked(appOf({ gen: "g", sent: [held] }), early), ["install(held)"]);
  // A record never marked reads from 0 too.
  assert.deepEqual(await machineBlocked(appOf({ gen: "g", sent: [held] }), {}), ["install(held)"]);
  // The list reset under the mark (a reload in the pass): blocked, shorter or grown back past the mark.
  const reset = {};
  const reloaded = appOf({ gen: "g", n: 5 }, { gen: "g", sent: [] });
  await markSent(reloaded, reset);
  assert.deepEqual(await machineBlocked(reloaded, reset), ["__um.sent was reset"]);
  const regrown = {};
  const again = appOf({ gen: "g1", n: 1 }, { gen: "g2", sent: [held, ok, ok] });
  await markSent(again, regrown);
  assert.deepEqual(await machineBlocked(again, regrown), ["__um.sent was reset"]);
});

test("Tier 2: leftover rows are one phantom-row-end a leftover integration, and the end-of-sweep records are no coverage", () => {
  const recs = leftoverRecords(["notion", "linear", "notion"], "desktop-dark");
  assert.deepEqual(recs.map((r) => r.id), ["notion", "linear"]);
  assert.deepEqual(gateBlocking(recs).map((b) => `${b.id}:${b.code}`), ["notion:phantom-row-end", "linear:phantom-row-end"]);
  assert.match(recs[0].findings[0].what, /^2 connections left on the hub after the sweep \(2 integrations left in all\)$/);
  assert.match(recs[1].findings[0].what, /^a connection left on the hub after the sweep \(2 integrations left in all\)$/);
  assert.equal(leftoverRecords(["notion"], "c")[0].findings[0].what, "a connection left on the hub after the sweep");
  assert.deepEqual(leftoverRecords([], "c"), []);
  // Coverage counts the sweep's own records only: 1 manifest swept in the cell, and it was clean.
  const all = [{ id: "notion", kind: "oauth" }, { id: "linear", kind: "oauth" }];
  const records = [
    { id: "notion", kind: "oauth", cell: "desktop-dark", phase: "linux", findings: [], ux: [] },
    ...recs,
    { id: "linear", cell: "desktop-dark", phase: "end", findings: [], ux: [{ code: "added-tool-stays", what: "x" }] },
  ];
  const md = markdown({ cells: [{ cell: "desktop-dark", records: records.length, ms: 1000, notes: [] }], records, all });
  assert.match(md, /\| oauth \| 2 \| 1\/1 \|/);
  assert.match(md, /- \*\*phantom-row-end\*\* \(2 manifests\)/, "the findings still list every leftover");

  // A macOS-only manifest swept in both phases is one manifest: clean only when both its records are.
  const mac = [{ id: "imessage", kind: "local_permission" }, { id: "apple-notes", kind: "local_permission" }];
  const both = [
    { id: "imessage", cell: "phone-dark", phase: "linux", findings: [], ux: [] },
    { id: "imessage", cell: "phone-dark", phase: "macos", findings: [], ux: [] },
    { id: "apple-notes", cell: "phone-dark", phase: "linux", findings: [], ux: [] },
    { id: "apple-notes", cell: "phone-dark", phase: "macos", findings: [{ sev: "P1", code: "stuck-disabled", what: "x" }], ux: [] },
  ];
  const md2 = markdown({ cells: [{ cell: "phone-dark", records: both.length, ms: 1000, notes: [] }], records: both, all: mac });
  assert.match(md2, /\| local_permission \| 2 \| 1\/2 \|/, "swept never exceeds n");
});

test("Tier 2: secret fields get values of their own; one also typed into a plain field is not a secret", () => {
  const a = syntheticSecret(0);
  const b = syntheticSecret(1);
  assert.match(a, /^e2e-secret-0-[a-z0-9]+$/);
  assert.notEqual(a, b);
  assert.notEqual(syntheticSecret(0), a, "never the same twice");
  assert.deepEqual(secretsTyped([a, b, "shared-value-0123456789"], ["https://e2e.example.invalid", "shared-value-0123456789"]), [a, b]);
  // nextcloud-files: a user name shown on the sheet is no echo of the app password.
  const kept = secretsTyped([a], ["e2e-test-value-0123456789"]);
  assert.deepEqual(secretEcho(kept, "Signed in as e2e-test-value-0123456789"), []);
  assert.deepEqual(secretEcho(kept, `Refused: ${a}`), [a]);
});

test("Tier 2: a secret typed into a sheet must not come back as words", () => {
  assert.deepEqual(secretEcho(["lin_api_abcdefghij0123"], ["Couldn't sign in with lin_api_abcdefghij0123", ""]), ["lin_api_abcdefghij0123"]);
  assert.deepEqual(secretEcho(["lin_api_abcdefghij0123"], "Couldn't sign in: the key was refused"), []);
  assert.deepEqual(secretEcho(["short", "1234567890123"], "short 1234567890123"), [], "short or digit-only values are a coincidence");
  assert.deepEqual(secretEcho(undefined, "x"), []);
});

test("Tier 1: an unknown --only id is refused, never an empty plan that passes", () => {
  const r = spawnSync(process.execPath, [TIER1, "--static-only", "--only", "github,no-such-built-in"], { encoding: "utf8", timeout: 60_000 });
  assert.equal(r.status, 2, r.stderr);
  assert.match(r.stderr, /no such built-in: no-such-built-in/);
});

test("gate: a waiver file that is missing or malformed is a bad call; a dry run names it", () => {
  const dir = mkdtempSync(join(tmpdir(), "gate-w-"));
  try {
    assert.equal(gate(["--force", "--dry-run", "--known-waivers", join(dir, "nope.txt")]).code, 2);
    writeFileSync(join(dir, "bad.txt"), "not a waiver\n");
    assert.equal(gate(["--force", "--dry-run", "--known-waivers", join(dir, "bad.txt")]).code, 2);
    writeFileSync(join(dir, "ok.txt"), "# none yet\ngithub:install_asset_404\n");
    const r = gate(["--force", "--dry-run", "--known-waivers", join(dir, "ok.txt")]);
    assert.equal(r.code, 0, r.err);
    assert.match(r.out, /^waivers: \S+ok\.txt$/m);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gate: a tier that crashes fails the gate (exit 3, gate.json pass:false), and stale reports are never read", () => {
  const dir = mkdtempSync(join(tmpdir(), "gate-crash-"));
  try {
    const bins = join(dir, "bin");
    mkdirSync(bins);
    // A pill-hub that refuses everything: Tier 1 cannot start its hub and exits 2.
    putBins(bins, ["pill-hub", "pill-node", "pill-printenv", ...builtInHelpers()], 'echo \'{"ok":false,"error":"stub refuses"}\'\nexit 1');
    const out = join(dir, "out");
    mkdirSync(out);
    // A passing report left from an earlier run must not decide this one.
    writeFileSync(join(out, "tier1.json"), JSON.stringify({ gate: { breaches: [] } }));
    const r = gate(["--force", "--tier1-only", "--os", "linux", "--only", "github", "--bin-dir", bins, "--out", out]);
    assert.equal(r.code, 3, r.err + r.out);
    const j = JSON.parse(readFileSync(join(out, "gate.json"), "utf8"));
    assert.equal(j.pass, false);
    assert.equal(j.tiers.tier1.exit, 2);
    assert.match(j.tiers.tier1.unwaivable[0], /crashed \(exit 2\)/);
    assert.match(readFileSync(join(out, "tier1.log"), "utf8"), /pill-hub init/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gate: pill.tail is refused before --build runs anything", () => {
  const dir = mkdtempSync(join(tmpdir(), "gate-b-"));
  try {
    const r = gate(["--force", "--build", "--tier1-only", "--out", join(dir, "out")], { env: { SOME_REMOTE: "https://pill.tail" } });
    assert.equal(r.code, 2, r.err);
    assert.match(r.err, /refusing: the environment still names pill\.tail/);
    assert.doesNotMatch(r.err, /cargo|Compiling|boat-rust/);
    const j = JSON.parse(readFileSync(join(dir, "out", "gate.json"), "utf8"));
    assert.equal(j.pass, false);
    assert.match(j.error, /pill\.tail/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ---- the scripts' cargo builds

/**
 * A cargo that writes its call to `calls`, then fails if it is call `failCall` (from 1), else puts each program the
 * call names in its target folder (`-p pill-hub` with no `--bin` is the hub's own).
 */
const cargoStub = (calls, failCall) => `echo "\${CARGO_TARGET_DIR:-}|$PWD|$*" >>"${calls}"
[ "$(wc -l <"${calls}" | tr -d ' ')" = "${failCall}" ] && exit 101
target="\${CARGO_TARGET_DIR:-$PWD/target}" bins="" all="$*"
while [ $# -gt 0 ]; do
  case "$1" in
    --bin) bins="$bins $2"; shift ;;
    --bin=*) bins="$bins \${1#--bin=}" ;;
    --example) bins="$bins examples/$2"; shift ;;
    --target-dir) target="$2"; shift ;;
  esac
  shift
done
case "$all" in *"-p pill-hub"*) [ -n "$bins" ] || bins=pill-hub ;; esac
mkdir -p "$target/release/examples"
for b in $bins; do printf '#!/bin/sh\\nexit 1\\n' >"$target/release/$b"; chmod 755 "$target/release/$b"; done
exit 0`;

/** `script`'s own build with that cargo, in a pill/ of its own: the real one's entries linked, but its target folder and its scripts/ stubs. */
function buildRun(script, args, { failCall = 0 } = {}) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "matrix-build-")));
  try {
    const pill = join(dir, "pill");
    const home = join(dir, "home");
    const bin = join(home, ".cargo", "bin");
    const calls = join(dir, "cargo.calls");
    mkdirSync(pill);
    for (const name of readdirSync(PILL)) if (!["scripts", "target"].includes(name)) symlinkSync(join(PILL, name), join(pill, name));
    putBins(join(pill, "scripts"), ["boat-rust-tools.sh", "boat-rust-env.sh"], ":");
    putBins(bin, ["cargo"], cargoStub(calls, failCall));
    putBins(bin, ["rustup", "uv", "brew", "npm", "sw_vers", "python3", "xcode-select"], "echo stub");
    const mac = script.includes("macos");
    if (mac) putBins(bin, ["uname"], "echo Darwin");
    // The gate needs the real node for its verdict; the other two only start the matrix with it.
    const gated = script.includes("gate");
    if (!gated) putBins(bin, ["node"], `case "$1" in -e|--version) exit 0 ;; esac\necho "$*" >>"${dir}/node.calls"`);
    const out = join(dir, "out");
    mkdirSync(out);
    const env = { PATH: `${bin}:${process.env.PATH}`, HOME: home, PILL_MATRIX_OUT: out, ...(gated ? { NODE_OPTIONS: "--preserve-symlinks --preserve-symlinks-main" } : {}) };
    const r = spawnSync("bash", [join(pill, "e2e", "scripts", script), ...args, ...(gated ? ["--out", out] : [])], { cwd: dir, encoding: "utf8", timeout: 60_000, env });
    const read = (path) => (existsSync(path) ? readFileSync(path, "utf8").trim() : null);
    const target = gated ? join(pill, "target") : join(home, "icm-target");
    return {
      code: r.status,
      err: r.stderr,
      builds: (read(calls) ?? "").split("\n").filter((line) => line.split("|")[2]?.startsWith("build ")),
      bins: existsSync(join(target, "release")) ? readdirSync(join(target, "release")).filter((f) => f !== "examples").sort() : [],
      ran: existsSync(join(out, "tier1.log")) || existsSync(join(dir, "node.calls")),
      result: read(join(out, "matrix-exit-code")),
      verdict: JSON.parse(read(join(out, "gate.json")) ?? "null"),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

for (const [script, args] of [
  ["release-connect-matrix-gate.sh", ["--force", "--build", "--tier1-only", "--only", "github"]],
  ["integration-matrix-boat.sh", []],
  ["integration-matrix-macos.sh", ["--gate"]],
]) {
  test(`${script}: its build puts the hub, the node and every built-in helper side by side; any one cargo call that fails stops it`, () => {
    const built = buildRun(script, args);
    assert.deepEqual(built.bins, ["pill-hub", "pill-node", "pill-printenv", ...builtInHelpers()].sort(), built.err);
    assert.equal(built.ran, true, built.err);
    assert.ok(built.builds.some((call) => call.includes("-p pill-plugin")));
    // Each call failing alone, those before it having passed: the helpers' and the node's, not only the first.
    for (let n = 1; n <= built.builds.length; n++) {
      const r = buildRun(script, args, { failCall: n });
      const why = `call ${n} failed: ${built.builds[n - 1]}\n${r.err}`;
      assert.deepEqual([r.builds.length, r.ran], [n, false], why);
      if (script.includes("macos")) assert.deepEqual([r.code, r.result], [0, "setup_failed"], why);
      else assert.equal(r.code, script.includes("gate") ? 3 : 101, why);
      if (script.includes("gate")) {
        assert.equal(r.verdict.pass, false);
        assert.match(r.verdict.error, /^build failed \(exit 101\)$/);
      }
    }
  });
}

// ------------------------------------------------------------------ which built-ins a change needs tried

const VISIBLE = visibleBuiltIns();
const CATALOG = builtInCatalog();
const MANIFEST = "pill/plugins/integrations";

test("scope: a change inside built-ins' own folders tries those alone, sorted; documents beside it change nothing", () => {
  const of = (...files) => decide({ files, catalog: CATALOG });
  const one = of(`${MANIFEST}/exa/pill-plugin.json`);
  assert.deepEqual([one.run, one.scope, one.slugs], [true, "manifests", ["exa"]]);
  assert.deepEqual(of(`${MANIFEST}/linear/icon.svg`, `${MANIFEST}/exa/AUDIT.md`, `${MANIFEST}/linear/pill-plugin.json`).slugs, ["exa", "linear"]);
  assert.deepEqual(of("plugins/integrations/exa/pill-plugin.json").slugs, ["exa"], "from the inner pill/ folder");
  const docs = of(`${MANIFEST}/exa/pill-plugin.json`, "README.md", "pill/README.md", "pill/docs/architecture.md", "pill/changelog/redpill.json");
  assert.deepEqual([docs.scope, docs.slugs], ["manifests", ["exa"]]);
  // The decision a real call prints, with the built-ins of this checkout.
  assert.deepEqual(main(["--files", `${MANIFEST}/exa/pill-plugin.json`]).slugs, ["exa"]);
});

test("each release track expects what its own hubs offer: one lived with on Redpill alone is not asked of Stable", () => {
  const redpill = visibleBuiltIns(undefined, heldBack(trackOf("redpill").features));
  const stable = visibleBuiltIns(undefined, heldBack(trackOf("stable").features));
  const more = [...redpill].filter((id) => !stable.has(id));
  assert.deepEqual([[...stable].filter((id) => !redpill.has(id)), [...VISIBLE]], [[], [...redpill]], "Stable offers none Redpill does not; Redpill unless told");
  const call = (...args) => spawnSync("node", args, { encoding: "utf8", timeout: 60_000 });
  // The gate's own answers, as its script asks for them.
  assert.equal(call(VERDICT, "--check-only", "exa", "--track", "stable").stdout.trim(), "exa");
  for (const id of more) {
    assert.equal(call(VERDICT, "--check-only", id).stdout.trim(), id);
    const held = call(VERDICT, "--check-only", id, "--track", "stable");
    assert.deepEqual([held.status, /no such built-in offered to connect/.test(held.stderr)], [2, true], id);
    const file = `${MANIFEST}/${id}/pill-plugin.json`;
    assert.deepEqual([main(["--files", file]).slugs.includes(id), main(["--files", file, "--track", "stable"]).scope], [true, "full"], id);
  }
  // A Stable run that tried all a Stable hub offers has no gap in it, and one that left out any more does.
  const out = mkdtempSync(join(tmpdir(), "gate-track-"));
  try {
    const verdict = (ids, ...track) => {
      writeFileSync(join(out, "tier1.json"), JSON.stringify({ results: ids.map((id) => ({ id })), gate: { breaches: [] } }));
      return call(VERDICT, "--out", out, "--decision", '{"run":true}', "--tier1", "0", "--expect", "all", ...track);
    };
    assert.equal(verdict([...stable], "--track", "stable").status, 0);
    assert.equal(verdict([...redpill]).status, 0);
    assert.equal(verdict([...stable].slice(1), "--track", "stable").status, 3);
    if (more.length) assert.equal(verdict([...stable]).status, 3, "the same run is not all of Redpill's");
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
  assert.throws(() => main(["--force", "--track", "beta"]), /redpill or stable/);
  // Every helper the script asks is told the track.
  const script = readFileSync(GATE, "utf8");
  assert.equal(script.match(/\$\{track:\+--track "\$track"\}/g).length, 3);
  assert.match(script, /^verdict\(\) \{.* --track "\$\{track:-redpill\}" /m);
  assert.match(readFileSync(RELEASE_GATE, "utf8"), /--installers "\$scope" --track "\$track"/);
  assert.equal(call(VERDICT, "--installers", "exa", "--track", "stable").status, 0);
});

test("scope: anything shared, unknown, removed or held back beside a manifest tries every built-in", () => {
  const exa = `${MANIFEST}/exa/pill-plugin.json`;
  const full = (files, opts = {}) => {
    const d = decide({ files, catalog: CATALOG, ...opts });
    assert.deepEqual([d.run, d.scope, d.slugs], [true, "full", []], files.join(" "));
  };
  // Every trigger that is not a manifest's, and shared code that is no trigger alone.
  for (const p of TRIGGERED.filter((p) => !p.startsWith(`${MANIFEST}/`))) full([exa, p]);
  for (const p of ["pill/crates/hub/src/runner.rs", "pill/crates/proto/src/lib.rs", "pill/crates/node/src/lib.rs", "pill/crates/record/src/lib.rs", "pill/crates/plugin/src/manifest.rs", "crates/plugin-guard/src/lib.rs", "pill/client/app/src/design/base.css", "pill/client/app/demo/run.mjs", "pill/e2e/lib/hub.mjs", "pill/plugins/harnesses/codex/manifest.json", "Cargo.lock", "rust-toolchain.toml", "pill/something/new.txt"]) full([exa, p]);
  // Words a program may read are not documents: only the ones INERT names, the changelog and a top folder's own.
  for (const p of ["pill/docs/plugins/pill-plugin.schema.json", "pill/docs/plugins/channel.md", "pill/docs/pill-sandbox-plugin-spec.md", "pill/docs/a-new-one.md", "pill/changelog/other.json", "pill/crates/hub/src/prompts/x.md", "pill/client/app/src/help.md", "pill/e2e/README.md"]) full([exa, p]);
  // The manifests' own root, a folder itself, and paths that do not say plainly where they are.
  for (const p of [`${MANIFEST}/README.md`, `${MANIFEST}.json`, `${MANIFEST}/exa`, `${MANIFEST}/exa/../../../crates/hub/src/way_in.rs`, `PILL/PLUGINS/INTEGRATIONS/exa/pill-plugin.json`]) full([p]);
  // Removed, renamed away (both its paths count), or held back.
  full([`${MANIFEST}/no-longer-here/pill-plugin.json`]);
  full(parseFileList(`R100\t${MANIFEST}/no-longer-here/pill-plugin.json\t${exa}`));
  const held = readdirSync(join(PILL, "plugins/integrations")).find((id) => !VISIBLE.has(id));
  assert.ok(held, "no built-in is held back: name another case");
  full([`${MANIFEST}/${held}/pill-plugin.json`, exa]);
  // Forced, or with no catalog to check against: never narrowed.
  full([exa], { force: true });
  full([exa], { forceFull: true });
  full([exa], { catalog: null });
  assert.equal(decide({ files: ["README.md"], forceFull: true }).scope, "full");
  assert.deepEqual([decide({ files: UNRELATED, catalog: CATALOG }).run, decide({ files: UNRELATED, catalog: CATALOG }).scope], [false, "none"]);
});

test("scope: a document compiled into a program or the app is never INERT", () => {
  // Every docs/ or changelog/ file the Rust crates or the web app take in as they are built.
  const r = spawnSync("grep", ["-rhoE", "--include=*.rs", "--include=*.ts", "--include=*.tsx", String.raw`(include_(str|bytes)!\("|from ")(\.\./)+docs/[A-Za-z0-9_./-]+`, join(PILL, "crates"), join(PILL, "client/app/src")], { encoding: "utf8", maxBuffer: 1 << 24 });
  const docs = [...new Set(r.stdout.split("\n").filter(Boolean).map((l) => `pill/docs/${l.split("docs/").at(-1)}`))];
  for (const known of ["pill/docs/plugins/channel.md", "pill/docs/plugins/pill-plugin.schema.json", "pill/docs/pill-sandbox-plugin-spec.md"]) assert.ok(docs.includes(known), `${known} is no longer found: is the search still right?`);
  for (const doc of docs) assert.ok(!INERT.some((re) => re.test(doc)), `${doc} is compiled in`);
});

test("scope: a changed built-in brings those that sign in with it, and that it signs in with, and theirs", () => {
  const of = (id, catalog = CATALOG) => decide({ files: [`${MANIFEST}/${id}/pill-plugin.json`], catalog }).slugs;
  assert.deepEqual(of("agent-browser"), ["agent-browser", "uber"], "Uber signs in with Web Browser");
  assert.deepEqual(of("uber"), ["agent-browser", "uber"], "Web Browser's own page names what signs in with it");
  assert.deepEqual(main(["--files", `${MANIFEST}/agent-browser/pill-plugin.json`]).slugs, ["agent-browser", "uber"]);
  // Every edge the manifests declare, whichever way in names it.
  const uber = JSON.parse(readFileSync(join(PILL, "plugins/integrations/uber/pill-plugin.json"), "utf8"));
  assert.deepEqual(uber.auth.requires_integrations, ["dev.pill.agent-browser"], "moved: is the edge still read?");

  const dir = mkdtempSync(join(tmpdir(), "manifests-"));
  try {
    const put = (slug, auth = {}, id = `dev.pill.${slug}`) => {
      mkdirSync(join(dir, slug), { recursive: true });
      writeFileSync(join(dir, slug, "pill-plugin.json"), typeof auth === "string" ? auth : JSON.stringify({ id, auth }));
    };
    put("exa");
    put("linear", { requires_integrations: ["dev.pill.exa"] });
    put("github", { providers: [{ id: "x", requires_integrations: ["linear"] }] });
    put("uber", { requires_integrations: ["dev.pill.exa"] });
    put("aws");
    const cat = () => builtInCatalog(dir, new Set(["uber"]));
    assert.deepEqual(of("exa", cat()), ["exa", "github", "linear"], "a neighbour's neighbour too; one held back is not offered");
    assert.deepEqual(of("aws", cat()), ["aws"]);
    for (const [bad, says] of [["{", /github's manifest could not be read/], [{ requires_integrations: "exa" }, /not a list of ids/], [{ requires_integrations: ["dev.pill.gone"] }, /requires dev\.pill\.gone, which is not here/]]) {
      put("github", bad);
      assert.throws(cat, says);
    }
    put("github", {}, 7);
    assert.throws(cat, /it has no id/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gate: the scope reaches both tiers as --only; --force-full and shared changes pass none; the member's --only stands", () => {
  const plan = (...args) => {
    const r = gate([...args, "--dry-run"]);
    assert.equal(r.code, 0, r.err);
    const only = (t) => new RegExp(`^tier${t}: .* --only (\\S+)`, "m").exec(r.out)?.[1] ?? null;
    return [only(1), only(2)];
  };
  const files = `${MANIFEST}/linear/pill-plugin.json,${MANIFEST}/exa/pill-plugin.json`;
  assert.deepEqual(plan("--files", files), ["exa,linear", "exa,linear"]);
  assert.deepEqual(plan("--files", files, "--force-full"), [null, null]);
  assert.deepEqual(plan("--files", files, "--force"), [null, null]);
  assert.deepEqual(plan("--files", `${files},pill/crates/proto/src/integrations.rs`), [null, null]);
  assert.deepEqual(plan("--files", files, "--only", "github,github"), ["github", "github"], "named twice is tried once");
  assert.equal(gate(["--force-full", "--only", "exa", "--dry-run"]).code, 2);
  assert.equal(gate(["--force", "--only", "exa,no-such-built-in", "--dry-run"]).code, 2);
  assert.match(gate(["--files", "README.md"]).out, /^skip: /m);
});

// ------------------------------------------------------------------ Tier 2's shards, and what was tried

/** What a clean sweep of `ms` leaves: each in every cell, a macOS-only one in both phases. */
const swept = (ms, cells = CELLS) => cells.flatMap((cell) => ms.flatMap((m) => (m.linux ? ["linux"] : ["linux", "macos"]).map((phase) => ({ id: m.id, cell, phase, findings: [], ux: [] }))));
const pick = (...ids) => manifests().filter((m) => ids.includes(m.id));

test("Tier 2: any number of shards covers each cell's manifests exactly once, and merges the same whichever ended first", () => {
  const all = manifests().filter((m) => VISIBLE.has(m.id));
  const order = new Map(all.map((m, i) => [m.id, i]));
  const cells = CELLS.map((c) => ({ viewport: c.split("-")[0], theme: c.split("-")[1] }));
  const run = (shards) =>
    jobsOf(cells, shards).map((j) => {
      const cell = `${j.viewport}-${j.theme}`;
      return { cell, records: swept(shardOf(all, j.shard), [cell]), notes: [], ms: 1 };
    });
  const at = (id) => order.get(id);
  const whole = mergeParts(run(1), at);
  assert.equal(coverageOf(whole.records, all, CELLS).ok, true);
  for (const shards of [2, 4, 7]) {
    const parts = run(shards);
    assert.equal(parts.length, 6 * shards);
    assert.deepEqual(mergeParts(parts, at), whole, `${shards} shards`);
    assert.deepEqual(mergeParts([...parts].reverse(), at), whole);
  }
  const failed = run(2);
  failed[3].error = "the worker exited SIGKILL\nmore";
  assert.deepEqual(mergeParts(failed, at).cells.filter((c) => c.error).map((c) => [c.cell, c.error]), [[failed[3].cell, "the worker exited SIGKILL"]]);
});

test("Tier 2: one tuple missing, twice or not asked for fails, never judged by the count", () => {
  const ms = pick("exa", "imessage");
  assert.deepEqual(ms.map((m) => m.linux), [true, false], "one of each kind");
  const good = swept(ms);
  assert.equal(good.length, 18);
  assert.deepEqual(coverageOf([...good, { id: "exa", cell: "desktop-dark", phase: "end", findings: [] }], ms, CELLS), { ok: true, expected: 18, swept: 18, missing: [], duplicate: [], unexpected: [] });
  const judge = (records, code = 0) => judgeTier("tier2", code, t2Report(records), new Set(), ms);
  assert.deepEqual([judge(good).pass, judge(good).crashed], [true, false]);
  const lost = good.filter((r) => !(r.id === "imessage" && r.cell === "phone-dark" && r.phase === "macos"));
  const once = good.find((r) => r.id === "exa" && r.cell === "ipad-light");
  const cases = {
    missing: [lost, "imessage@phone-dark/macos"],
    duplicate: [[...good, once], "exa@ipad-light/linux"],
    unexpected: [[...good, { ...once, id: "github" }], "github@ipad-light/linux"],
  };
  for (const [kind, [records, key]] of Object.entries(cases)) {
    assert.deepEqual(coverageOf(records, ms, CELLS)[kind], [key]);
    for (const code of [0, 1]) {
      const v = judge(records, code);
      assert.deepEqual([v.pass, v.crashed], [false, true], `${kind}, exit ${code}`);
      assert.match(v.unwaivable.join("\n"), new RegExp(`^harness_crash: 1 of 18 .*${key}`, "m"));
    }
  }
  // One lost and one twice: the right number of records.
  const both = judge([...lost, once]);
  assert.equal([...lost, once].length, good.length);
  assert.equal(both.unwaivable.length, 2);
  assert.equal(judge([]).pass, false);
  assert.equal(judgeTier("tier2", 0, null, new Set(), ms).pass, false, "exit 0 with no report is no pass");
  assert.equal(coverageOf([], [], CELLS).ok, false, "nothing to sweep is no clean sweep");
});

test("Tier 1: a built-in never tried, or twice, fails though the tier said it passed", () => {
  const results = (...ids) => ids.map((id) => ({ id }));
  assert.equal(tier1Coverage(results("exa", "imessage"), ["imessage", "exa"]).ok, true);
  assert.deepEqual(tier1Coverage(results("exa"), ["exa", "imessage"]).missing, ["imessage"]);
  assert.deepEqual(tier1Coverage(results("exa", "exa"), ["exa"]).duplicate, ["exa"]);
  assert.equal(tier1Coverage(undefined, ["exa"]).ok, false);
  const v = judgeTier("tier1", 0, { ...t1Report([]), results: results("exa") }, new Set(), pick("exa", "imessage"));
  assert.deepEqual([v.pass, v.crashed], [false, true]);
  assert.deepEqual(expectedBuiltIns("all"), [...VISIBLE].sort());
  assert.deepEqual(expectedBuiltIns("linear,exa,linear"), ["linear", "exa"]);
  for (const bad of ["", " , ", "exa,nope"]) assert.throws(() => expectedBuiltIns(bad));
});

test("Tier 2's default workers fit the machine, and shards the manifests", () => {
  const GiB = 2 ** 30;
  assert.deepEqual(uiPlan({ manifests: 231, cpus: 16, memory: 31.3 * GiB }), { workers: 6, shards: 4 }, "CPUs left for Tier 1's installs");
  assert.deepEqual(uiPlan({ manifests: 231, cpus: 8, memory: 15.6 * GiB }), { workers: 2, shards: 4 });
  assert.deepEqual(uiPlan({ manifests: 231, cpus: 64, memory: 16 * GiB }), { workers: 5, shards: 4 }, "or what the memory holds");
  assert.deepEqual(uiPlan({ manifests: 231, cpus: 2, memory: 1 * GiB }), { workers: 1, shards: 4 });
  assert.deepEqual(uiPlan({ manifests: 1, cpus: 64, memory: 256 * GiB }), { workers: 6, shards: 1 });
});

/** AT_REST in a fake page: `draw(frame)` is the sheet's `{ top, moving, gone }` in each frame drawn (null: none drawn). */
async function rest(draw, ms = 1000) {
  let frame = 0;
  let now = draw(0);
  const timers = [];
  const queue = [];
  const sheet = {
    parentElement: null,
    get isConnected() { return !now.gone; },
    getBoundingClientRect: () => ({ left: 0, top: now.top, width: 390, height: 500 }),
    getAnimations: () => (now.moving ? [{ pending: now.moving === "pending", playState: "running", effect: { getComputedTiming: () => ({ endTime: now.moving === "forever" ? Infinity : 300 }) } }] : []),
  };
  const page = { document: { querySelectorAll: () => (now.none ? [] : [sheet]) }, performance: { now: () => frame * 16 }, requestAnimationFrame: (fn) => queue.push(fn), setTimeout: (fn) => timers.push(fn) };
  const got = new Function(...Object.keys(page), `return ${AT_REST(ms)}`)(...Object.values(page));
  while (queue.length && frame < 1000) {
    now = draw(++frame);
    if (!now) break;
    queue.shift()();
  }
  for (const fn of timers) fn();
  return { ok: await got, frame };
}

test("Tier 2: a sheet is at rest only once several frames drew it in one place with nothing moving it", async () => {
  // A slide a crowded machine has not begun: the same place, frame after frame, below the screen.
  const late = await rest((f) => (f < 20 ? { top: 844, moving: "pending" } : f < 30 ? { top: 844 - (f - 19) * 40, moving: true } : { top: 344 }));
  assert.equal(late.ok, true);
  assert.ok(late.frame >= 30 + REST_FRAMES, `at rest in frame ${late.frame}`);
  // One moved by its style alone, no animation to ask about.
  const styled = await rest((f) => ({ top: f < 30 ? 844 - f * 10 : 344 }));
  assert.ok(styled.ok && styled.frame >= 30 + REST_FRAMES);
  assert.equal((await rest(() => ({ top: 344, moving: "forever" }))).ok, true, "a spinner is no movement");
  assert.equal((await rest((f) => ({ top: f }))).ok, false, "never at rest: given up on");
  assert.equal((await rest((f) => ({ top: 344, gone: f > 2 }))).ok, false);
  assert.equal((await rest(() => ({ none: true }))).ok, false);
  assert.equal((await rest((f) => (f ? null : { top: 344 }))).ok, false, "no frame drawn is no hang");
});

test("Tier 2: a challenge drawn late is waited for; one the sheet explains away is not", async () => {
  const sheet = (o = {}) => ({ open: true, primary: { label: "Connect", disabled: true }, ...o, widgets: { wait: [], code: "", qr: false, fieldErrors: [], fault: [], ...o.widgets } });
  // Ready on the `on`th wait; each wait and look takes no time.
  const appOf = (on, looks) => {
    let waits = 0;
    let n = 0;
    return {
      waits: () => waits,
      until: async () => {
        if (++waits < on) throw new Error("not in time");
        return true;
      },
      run: async (x) => (x.includes("requestAnimationFrame") ? true : looks[Math.min(n++, looks.length - 1)]),
    };
  };
  const shown = async (app, most = 1000) => challengeShown(app, { ready: "READY" }, ["Connect"], 1, { most, pause: 0 });
  const late = appOf(3, [sheet(), sheet(), sheet({ widgets: { code: "E2E7-C0DE" } })]);
  assert.equal((await shown(late)).ch.widgets.code, "E2E7-C0DE", "cloudflare's code, drawn after the first look");
  assert.equal(late.waits(), 3);
  for (const [why, look, moved] of [
    ["closed", { open: false }, false],
    ["moved on to its next step", sheet({ primary: { label: "Open sign-in window", disabled: false } }), true],
    ["a field refused", sheet({ widgets: { fieldErrors: ["is required"] } }), false],
    ["a fault", sheet({ widgets: { fault: ["No."] } }), false],
  ]) {
    const app = appOf(99, [look]);
    assert.deepEqual([(await shown(app)).moved, app.waits()], [moved, 1], why);
  }
  const never = appOf(Infinity, [sheet()]);
  assert.equal((await shown(never, 30)).ch.widgets.code, "", "never drawn: given up on, for the check to say so");
});

/** A page whose `until` answers from `at(ms)`, on a clock of its own: `{ until, waited }`. */
function clockPage(t, at) {
  let now = 1_000;
  t.mock.method(Date, "now", () => now);
  const t0 = now;
  const waited = [];
  return {
    waited,
    until: async (expression, ms) => {
      waited.push(ms);
      for (const end = now + ms; now <= end; now += 50) {
        const v = at(now - t0, expression);
        if (v) return v;
      }
      throw new Error(`not in time: ${expression}`);
    },
  };
}

test("Tier 2: a sheet is read once its sign-in options are in, and for no longer than its bound", async (t) => {
  assert.deepEqual(await optionsWait(clockPage(t, () => true)), { ms: 0, settled: true });
  assert.deepEqual(await optionsWait(clockPage(t, (ms) => ms >= 2_000)), { ms: 2_000, settled: true });
  const never = await optionsWait(clockPage(t, () => false));
  assert.equal(never.settled, false);
  assert.ok(never.ms >= OPTIONS_MS && never.ms <= OPTIONS_MS + 100, `${never.ms}`);
});

test("Tier 2: options the sheet says did not load are asked for again, before anything is filled", async (t) => {
  // A sheet whose options come once "Try again" was pressed `on` times: loading for 8 s, then the fault (CatalogWait).
  const sheetOf = (on) => {
    let since = 1_000;
    let presses = 0;
    const lost = () => presses < on && Date.now() - since >= 8_000;
    const page = clockPage(t, () => presses >= on || lost());
    const run = async (x) => {
      assert.ok(x.includes(OPTIONS_LOST), "told apart from any other fault by its own words");
      if (!x.includes("click()")) return lost();
      if (!lost()) return false;
      presses++;
      since = Date.now();
      return true;
    };
    return { ...page, run, presses: () => presses };
  };
  const look = async (on) => {
    const app = sheetOf(on);
    return { ...(await optionsIn(app, { pause: 0 })), presses: app.presses() };
  };
  assert.deepEqual(await look(0), { ms: 0, settled: true, retries: 0, lost: false, presses: 0 });
  assert.deepEqual(await look(1), { ms: 8_000, settled: true, retries: 1, lost: false, presses: 1 });
  const never = await look(Infinity);
  assert.deepEqual([never.lost, never.retries, never.presses], [true, OPTIONS_TRIES, OPTIONS_TRIES], "given up on, in bounded time");
  assert.ok(never.ms <= (OPTIONS_TRIES + 1) * OPTIONS_MS, `${never.ms}`);
  // Come by themselves between the look and the press: nothing pressed, and no fault.
  let looks = 0;
  const raced = { ...clockPage(t, () => true), run: async (x) => !x.includes("click()") && !looks++ };
  assert.deepEqual(await optionsIn(raced, { pause: 0 }), { ms: 0, settled: true, retries: 0, lost: false });
  // The words are the app's own: changed there alone, the fault would be read as a form again.
  const app = readFileSync(resolve(PILL, "client/app/src/settings/integrations/SetupSheet.tsx"), "utf8");
  assert.ok(app.includes(`const lost = ${JSON.stringify(OPTIONS_LOST)};`));
});

test("Tier 2: a sheet, or the end of a refused call's spinner, drawn late on a crowded machine is no breach; one never drawn is, in bounded time", async (t) => {
  assert.ok(DRAWN_MS > 8_000 && DRAWN_MS <= CHALLENGE_MS, "past the 8 s a crowded machine overran, and no longer than a challenge gets");
  for (const [wait, looksAt] of [[sheetOpened, ".u-sheet"], [refusalSettled, ".um-int-wait"]]) {
    const prompt = clockPage(t, () => true);
    assert.equal(await wait(prompt), true);
    assert.equal(Date.now(), 1_000, "on time: nothing waited");
    const late = clockPage(t, (ms, expression) => ms >= 12_000 && expression.includes(looksAt));
    assert.equal(await wait(late), true, "drawn after 12 s");
    const never = clockPage(t, () => false);
    assert.equal(await wait(never), false);
    assert.deepEqual(never.waited, [DRAWN_MS]);
  }
  // The real node's own refusal keeps its longer bound.
  const real = clockPage(t, (ms) => ms >= 60_000);
  assert.equal(await refusalSettled(real, 120_000), true);
});

test("Tier 2: one shown under another's entry is tried in that one's sheet, in both phases still", () => {
  const all = manifests();
  assert.deepEqual(Object.fromEntries(all.filter((m) => m.under).map((m) => [m.id, m.under.id])), unifiedUnder());
  const dia = all.find((m) => m.id === "dia");
  assert.deepEqual([dia.under, dia.linux, dia.flow, dia.program], [{ id: "your-browser", name: "Your Browser", linux: true }, false, "local_permission", "pill-dia-mcp"]);
  const two = pick("dia", "your-browser");
  assert.deepEqual(coverageOf(swept(two), two, CELLS), { ok: true, expected: 18, swept: 18, missing: [], duplicate: [], unexpected: [] });
});

test("Tier 2: a child no machine can run is a breach where its parent's page or sheet offers it, and where either was not read", () => {
  const [dia] = pick("dia");
  const runs = ["Tool By browserskill bsk", "Extension BrowserSkill Updated by the browser", "Source MIT"];
  const choice = ["chrome", "edge", "arc"];
  const codes = (o) => childOffers(dia, { runs, choice, ...o }).map((f) => `${f.sev} ${f.code}`);
  assert.deepEqual(codes({}), [], "the parent's own Connect is no breach");
  assert.deepEqual(codes({ runs: [...runs, "Tool for Dia By pill.dev Pill"] }), ["P1 offers-unrunnable"]);
  assert.deepEqual(codes({ runs: [...runs, "Tool pill-dia-mcp"] }), ["P1 offers-unrunnable"]);
  assert.deepEqual(codes({ choice: [...choice, "dia"] }), ["P1 offers-unrunnable"]);
  for (const none of [[], null, undefined]) assert.deepEqual(codes({ runs: none, choice: none }), ["P1 what-runs-missing", "P1 browser-choice-missing"]);
});

/** Your Browser's sheet as `chooseChild` reads it: Runs on, the chips its machine offers, and the body of the one chosen. */
function browserSheet({ machines = ["linux", "mac"], chips = (on) => (on === "mac" ? ["chrome", "dia"] : ["chrome"]), body = (on, chip) => (chip === "dia" ? `What Dia needs on ${on === "mac" ? "Mac stand-in" : "Live studio"}` : "") } = {}) {
  let on = "linux";
  let chip = "chrome";
  let want = on;
  const log = [];
  const sel = { options: machines.map((value) => ({ value, disabled: false })), get value() { return want; }, set value(v) { want = v; }, dispatchEvent: (e) => { if (e.type === "change") (on = want), (chip = "chrome"), log.push(`on:${on}`); } };
  const chipOf = (id) => ({ getAttribute: () => String(chip === id), click: () => { chip = id; log.push(`chip:${id}`); } });
  const sheet = {
    querySelector: (q) => (q === '[data-k="on"]' ? { querySelector: (x) => (x === "select" ? sel : null) } : chips(on).map((id) => (q.endsWith(`[data-browser="${id}"]`) ? chipOf(id) : null)).find(Boolean) ?? null),
    querySelectorAll: () => [body(on, chip)].filter(Boolean).map((label) => ({ getClientRects: () => [1], getAttribute: () => label })),
  };
  const document = { querySelectorAll: () => [sheet] };
  const until = async (expression) => {
    for (let i = 0; i < 5; i++) if (new Function("document", "Event", `return ${expression}`)(document, Event)) return true;
    throw new Error("not in time");
  };
  return { until, log };
}

test("Tier 2: a child is tried on the Mac, in its own body: never its parent's read as its own", async () => {
  const [dia] = pick("dia");
  const mac = { id: "mac", name: "Mac stand-in" };
  const choose = (o) => {
    const app = browserSheet(o);
    return chooseChild(app, dia, mac, 1).then((why) => ({ why, log: app.log }));
  };
  assert.deepEqual(await choose(), { why: "", log: ["on:mac", "chip:dia"] }, "the machine, then the browser, each pressed once");
  assert.match((await choose({ machines: ["linux"] })).why, /Runs on never offers Mac stand-in/);
  assert.match((await choose({ chips: () => ["chrome"] })).why, /never among the browsers on Mac stand-in/);
  assert.match((await choose({ body: () => "" })).why, /its permissions are never drawn/, "Dia chosen, Chrome's body still up");
  assert.match((await choose({ body: () => "What Dia needs on Live studio" })).why, /its permissions are never drawn/, "Dia's body, on another machine");
});

test("the help says a macOS-only built-in is swept once a phase, as the README does", () => {
  const help = spawnSync("bash", [GATE, "--help"], { encoding: "utf8" }).stdout.replace(/\s+/g, " ");
  assert.match(help, /exactly once in Tier 1, and once in each cell and phase of Tier 2/);
  assert.doesNotMatch(help, /exactly once a cell/);
  // What the coverage check holds the reports to.
  const [mac] = manifests().filter((m) => !m.linux);
  const one = swept([mac]);
  assert.equal(coverageOf(one, [mac], CELLS).ok, true);
  assert.deepEqual([one.length, coverageOf(one.filter((x) => x.phase === "linux"), [mac], CELLS).ok], [CELLS.length * 2, false]);
});

test("Tier 2: a code asked for is the challenge, never a step to press on past; and each wait is timed", async (t) => {
  // Telegram by phone: "Send code", then the code's field over a "Continue" that could be pressed.
  const look = (asked) => ({ open: true, primary: { label: "Continue", disabled: false }, widgets: { wait: [], code: "", qr: false, asked, fieldErrors: [], fault: [] } });
  const shown = (at, asked) => {
    const page = clockPage(t, (ms) => ms >= at);
    return challengeShown({ ...page, run: async (x) => (x.includes("requestAnimationFrame") ? true : look(asked)) }, { ready: "READY" }, ["Send code"], 6000, { pause: 0 });
  };
  const { ch, ...asked } = await shown(300, true);
  assert.deepEqual([asked, ch.widgets.asked], [{ moved: false, up: true, ms: 300 }, true]);
  // The same foot with no field: a step only readied, pressed on.
  assert.equal((await shown(Infinity, false)).moved, true);
  // Late, past the first look: still timed from the press, and one never drawn says how long it was given.
  assert.deepEqual([(await shown(9_000, true)).up, (await shown(9_000, true)).ms >= 9_000], [true, true]);
  assert.equal((await shown(30_000, true)).up, true, "a busy host's 17.5 s and more is late, not missing");
  const never = await shown(Infinity, true);
  assert.equal(never.up, false);
  assert.ok(never.ms >= CHALLENGE_MS, `${never.ms}`);
});

test("Tier 2: the report says how long the challenges took, and which opening missed", () => {
  const opened = (ms, shown = true, attempt = 1) => ({ attempt, of: 5, method: "esc", ms, shown });
  const missing = "the QR never shows, nor a code asked for";
  const missed = (attempt, ms) => ({ sev: "P1", code: "challenge-missing", what: `${missing} (opening ${attempt} of 5, closed by esc, ${ms}ms after the press)`, state: "challenge", attempt, of: 5, method: "esc", challengeMs: ms });
  const records = [
    { id: "telegram", kind: "ways:qr_code", cell: "phone-dark", phase: "linux", checks: { challengeMs: [opened(900), opened(100), opened(15_010, false, 3)] }, findings: [missed(3, 15_010)], ux: [] },
    { id: "telegram", kind: "ways:qr_code", cell: "phone-light", phase: "linux", checks: { challengeMs: [opened(300)] }, findings: [], ux: [] },
    { id: "aws", cell: "phone-light", phase: "linux", findings: [], ux: [] },
  ];
  assert.deepEqual(challengeTimes(records), { openings: 4, shown: 3, p50: 300, p95: 900, max: 900 });
  assert.deepEqual(challengeTimes([]), { openings: 0, shown: 0, p50: 0, p95: 0, max: 0 });
  const md = markdown({ cells: [], records, all: [] });
  assert.match(md, /^- Challenge shown after its press: p50 300ms · p95 900ms · max 900ms \(3 of 4 openings\)$/m);
  assert.ok(md.includes(`${missing} — phone-dark (opening 3 of 5, closed by esc, 15010ms after the press)\n`), md);
  // Several cells, and openings, of one finding: each with its own, a finding of no opening with its cell alone.
  const more = [
    { ...records[0], findings: [missed(1, 45_010), missed(4, 45_020)] },
    { ...records[1], findings: [missed(2, 45_030)] },
    ...["phone-dark", "phone-light"].map((cell) => ({ id: "aws", kind: "keys", cell, phase: "linux", findings: [{ sev: "P1", code: "no-connect", what: "no Connect on its page" }], ux: [] })),
  ];
  const each = markdown({ cells: [], records: more, all: [] });
  assert.ok(each.includes(`${missing} — phone-dark (opening 1 of 5, closed by esc, 45010ms after the press; opening 4 of 5, closed by esc, 45020ms after the press), phone-light (opening 2 of 5, closed by esc, 45030ms after the press)\n`), each);
  assert.ok(each.includes("no Connect on its page — phone-dark, phone-light\n"), each);
  assert.doesNotMatch(markdown({ cells: [], records: [], all: [] }), /Challenge shown/);
  assert.deepEqual(gateBlocking(records).map((b) => `${b.id}:${b.code}`), ["telegram:challenge-missing"]);
});

test("a missing Telegram challenge is never a known waiver", () => {
  const known = parseWaivers(readFileSync(resolve(here, "../lib/integration-matrix/known-waivers.txt"), "utf8"));
  assert.ok(!known.has("telegram:challenge-missing"));
});

test("Tier 2 itself: a bad count is refused, and workers that cannot run leave gaps that fail --gate", () => {
  const UI = resolve(here, "../integration-connect-ui-matrix.mjs");
  const dir = mkdtempSync(join(tmpdir(), "ui-parts-"));
  try {
    const run = (...args) => spawnSync(process.execPath, [UI, "--gate", "--only", "exa", "--parts", join(dir, "parts"), "--json", join(dir, "t2.json"), ...args], { encoding: "utf8", timeout: 60_000, env: { ...process.env, CHROME: join(dir, "no-chrome"), TMPDIR: dir } });
    for (const bad of [["--shards", "x"], ["--shards", "0"], ["--workers", "-1"], ["--workers", "1.5"]]) assert.equal(run(...bad).status, 2, bad.join(" "));
    const r = run("--shards", "4", "--workers", "2");
    assert.equal(r.status, 1, r.stderr);
    const j = JSON.parse(readFileSync(join(dir, "t2.json"), "utf8"));
    assert.deepEqual([j.workers, j.shards, j.cells.length, j.coverage.missing.length], [2, 1, 6, 6], "no more shards than manifests");
    assert.match(r.stdout, /swept 0 of 6: 6 missing/);
    assert.equal(judgeTier("tier2", 1, j, new Set(), pick("exa")).crashed, true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ------------------------------------------------------------------ programs built already

const COMMIT = "c7535b37c52f94a1a44e911d7a444d5142cb2e76";
const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const T2_BINS = ["pill-hub", "pill-node", "pill-printenv", ...builtInHelpers(), "stand_in_node"];

/** A folder of programs (cargo's layout) and its manifest: `{ bins, manifest, write(change) }`. */
function bundle(dir) {
  const bins = join(dir, "bundle");
  putBins(bins, T2_BINS.slice(0, -1), "exit 7");
  putBins(join(bins, "examples"), ["stand_in_node"], "exit 8");
  const at = (name) => join(bins, name === "stand_in_node" ? "examples/stand_in_node" : name);
  const manifest = join(dir, "bins.json");
  const write = (change = () => {}) => {
    const m = { commit: COMMIT, binaries: Object.fromEntries(T2_BINS.map((n) => [n, { sha256: sha256(at(n)) }])) };
    change(m);
    writeFileSync(manifest, JSON.stringify(m));
  };
  write();
  return { bins, at, manifest, write };
}

test("stageBins: programs that match are put in place, by the names cargo gives them; relpath and a flat stand-in too", () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "bins-")));
  try {
    const b = bundle(dir);
    const into = join(dir, "target/release");
    const args = { dir: b.bins, into, need: T2_BINS, manifest: b.manifest, expectedCommit: COMMIT };
    const got = stageBins({ ...args, expectedCommit: COMMIT.toUpperCase() });
    assert.deepEqual([got.commit, got.verified, Object.keys(got.binaries)], [COMMIT, true, T2_BINS]);
    assert.equal(sha256(join(into, "examples/stand_in_node")), sha256(b.at("stand_in_node")));
    assert.deepEqual(readdirSync(into).sort(), ["examples", ...T2_BINS.slice(0, -1)].sort(), "nothing half-made left");
    // What was there is replaced, never written through: cargo hard-links it to a file of its own.
    const deps = join(dir, "deps-hub");
    rmSync(join(into, "pill-hub"));
    writeFileSync(deps, "cargo's own");
    linkSync(deps, join(into, "pill-hub"));
    stageBins(args);
    assert.equal(readFileSync(deps, "utf8"), "cargo's own");
    assert.equal(sha256(join(into, "pill-hub")), sha256(b.at("pill-hub")));
    // Already in place: checked there.
    assert.equal(stageBins({ ...args, dir: into }).verified, true);
    mkdirSync(join(b.bins, "linux"));
    renameSync(join(b.bins, "pill-hub"), join(b.bins, "linux/hub-x86_64"));
    renameSync(join(b.bins, "examples/stand_in_node"), join(b.bins, "stand_in_node"));
    const m = JSON.parse(readFileSync(b.manifest, "utf8"));
    m.binaries["pill-hub"].relpath = "linux/hub-x86_64";
    writeFileSync(b.manifest, JSON.stringify(m));
    const flat = join(dir, "again");
    stageBins({ ...args, into: flat });
    assert.deepEqual(readdirSync(flat).sort(), ["examples", ...T2_BINS.slice(0, -1)].sort());
    assert.equal(stageBins({ ...args, dir: flat, into: join(dir, "third"), manifest: null, expectedCommit: null }).verified, false, "no manifest: said to be unchecked");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("stageBins: any doubt is refused with nothing changed", () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "bins-bad-")));
  try {
    const cases = {
      "a changed program": [(b) => writeFileSync(b.at("pill-node"), "#!/bin/sh\nexit 0\n"), /pill-node: .* has sha256 \w{64}, the manifest says/],
      "a changed stand-in": [(b) => writeFileSync(b.at("stand_in_node"), "x"), /stand_in_node: .* the manifest says/],
      "a missing program": [(b) => rmSync(b.at("pill-hub")), /pill-hub: no .*pill-hub/],
      "one nobody may run": [(b) => chmodSync(b.at("pill-hub"), 0o644), /pill-hub: .* may not be run/],
      "a folder of its name": [(b) => (rmSync(b.at("pill-hub")), mkdirSync(b.at("pill-hub"))), /pill-hub: .* is not a file/],
      "one not listed": [(b) => b.write((m) => delete m.binaries["pill-quickbooks"]), /pill-quickbooks: the manifest does not list it/],
      "one listed with no sha256": [(b) => b.write((m) => (m.binaries["pill-hub"] = {})), /pill-hub: the manifest gives it no sha256/],
      "a relpath out of the folder": [(b) => b.write((m) => (m.binaries["pill-hub"].relpath = "../bundle/pill-hub")), /leaves the folder/],
      "an absolute relpath": [(b) => b.write((m) => (m.binaries["pill-hub"].relpath = b.at("pill-hub"))), /leaves the folder/],
      "another commit": [(b) => b.write((m) => (m.commit = "1".repeat(40))), /of commit 1{40}, not c7535b37/],
      "git's name for no commit": [(b) => b.write((m) => (m.commit = "0".repeat(40))), /names no full commit/],
      "no commit": [(b) => b.write((m) => delete m.commit), /names no full commit/],
      "a web app with no sha256": [(b) => b.write((m) => (m.dist = {})), /gives the built app no sha256/],
      "a short commit": [(b) => b.write((m) => (m.commit = COMMIT.slice(0, 12))), /names no full commit/],
      "no binaries": [(b) => b.write((m) => delete m.binaries), /lists no binaries/],
      "no JSON": [(b) => writeFileSync(b.manifest, "{"), /could not be read/],
      "no manifest": [(b) => rmSync(b.manifest), /could not be read/],
    };
    for (const [why, [spoil, says]] of Object.entries(cases)) {
      const own = mkdtempSync(join(dir, "case-"));
      const b = bundle(own);
      const into = join(own, "release");
      putBins(into, ["pill-hub"], "echo before");
      const before = sha256(join(into, "pill-hub"));
      spoil(b);
      assert.throws(() => stageBins({ dir: b.bins, into, need: T2_BINS, manifest: b.manifest, expectedCommit: COMMIT }), says, why);
      assert.equal(sha256(join(into, "pill-hub")), before, why);
      assert.deepEqual([...readdirSync(into), ...(existsSync(join(into, "examples")) ? readdirSync(join(into, "examples")) : [])].filter((f) => f !== "examples"), ["pill-hub"], `${why}: nothing left behind`);
    }
    assert.throws(() => stageBins({ dir, into: dir, need: ["x"], expectedCommit: COMMIT }), /no manifest/);
    assert.throws(() => readBinManifest(dir, COMMIT), /could not be read/);
    const b = bundle(mkdtempSync(join(dir, "case-")));
    b.write((m) => (m.commit = "0".repeat(40)));
    for (const none of [undefined, null, "", "0".repeat(40), COMMIT.slice(0, 12)]) assert.throws(() => stageBins({ dir: b.bins, into: join(dir, "none"), need: T2_BINS, manifest: b.manifest, expectedCommit: none }), /proves nothing without the full commit/, String(none));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the built app's digest: sha256sum's own over its files, whatever order they are in; a change, a link or an odd name shows", () => {
  const dir = mkdtempSync(join(tmpdir(), "dist-"));
  try {
    const app = join(dir, "dist");
    mkdirSync(join(app, "assets/a"), { recursive: true });
    for (const [f, text] of [["index.html", "<!doctype html>"], ["assets/z.js", "1"], ["assets/a/b.js", "2"], ["assets/a.js", "3"], ["assets/\u00e9.js", "4"]]) writeFileSync(join(app, f), text);
    const got = distDigest(app);
    assert.equal(got.files, 5);
    const sh = spawnSync("bash", ["-c", "find . -type f | sed 's|^\\./||' | LC_ALL=C sort | tr '\\n' '\\0' | xargs -0 sha256sum | sha256sum"], { cwd: app, encoding: "utf8" });
    if (sh.status === 0) assert.equal(got.sha256, sh.stdout.split(" ")[0], sh.stderr);
    assert.equal(spawnSync(process.execPath, [VERDICT, "--dist-digest", app], { encoding: "utf8" }).stdout.trim(), got.sha256);
    const b = bundle(dir);
    const check = () => checkDist({ dir: app, manifest: b.manifest, expectedCommit: COMMIT });
    assert.deepEqual(check(), { verified: false, ...got }, "a manifest that lists none: seen, not checked");
    assert.equal(checkDist({ dir: app }).verified, false);
    b.write((m) => (m.dist = { sha256: got.sha256.toUpperCase() }));
    assert.deepEqual(check(), { verified: true, ...got });
    for (const [why, spoil, mend] of [
      ["a changed file", () => writeFileSync(join(app, "assets/z.js"), "x"), () => writeFileSync(join(app, "assets/z.js"), "1")],
      ["one more", () => writeFileSync(join(app, "more"), ""), () => rmSync(join(app, "more"))],
      ["one renamed", () => renameSync(join(app, "assets/z.js"), join(app, "assets/y.js")), () => renameSync(join(app, "assets/y.js"), join(app, "assets/z.js"))],
    ]) {
      spoil();
      assert.throws(check, /has digest \w{64}, the manifest says/, why);
      mend();
      assert.equal(check().verified, true, why);
    }
    symlinkSync("index.html", join(app, "link"));
    assert.throws(() => distDigest(app), /link, which is not a file/);
    rmSync(join(app, "link"));
    writeFileSync(join(app, "a\nb"), "");
    assert.throws(() => distDigest(app), /odd name/);
    mkdirSync(join(dir, "empty"));
    assert.throws(() => distDigest(join(dir, "empty")), /no built app/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ------------------------------------------------------------------ the entrypoint with both tiers

/** A tier's stand-in: says it started, waits for the other (`meet`), then writes `plan`'s report and exits as told. */
const TIER_STUB = `
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
const [dir, tier, ...args] = process.argv.slice(2);
const plan = JSON.parse(readFileSync(dir + "/plan.json", "utf8"));
const mine = plan["tier" + tier];
const said = { args, home: process.env.HOME, tmp: process.env.TMPDIR ?? null, chrome: process.env.CHROME ?? null, names: Object.keys(process.env), pid: process.pid };
writeFileSync(dir + "/started" + tier, JSON.stringify(said));
const other = dir + "/started" + (tier === "1" ? "2" : "1");
for (let i = 0; plan.meet && !existsSync(other); i++) {
  if (i > 400) process.exit(9);
  await new Promise((r) => setTimeout(r, 25));
}
if (mine.child) {
  // As e2e/lib/proc.mjs: a child in a group of its own, stopped by this process alone, a while after it is told to end.
  const { spawn } = await import("node:child_process");
  const c = spawn("sleep", ["60"], { detached: true, stdio: "ignore" });
  writeFileSync(dir + "/child", String(c.pid));
  process.on("SIGTERM", () => setTimeout(() => (c.kill("SIGKILL"), process.exit(143)), 1800));
}
if (mine.hang) await new Promise((r) => setTimeout(r, 60000));
await new Promise((r) => setTimeout(r, mine.wait ?? 0));
if (mine.spoil) writeFileSync(mine.spoil, "not a waiver\\n");
for (const name of mine.plant?.names ?? []) writeFileSync(mine.plant.dir + "/" + name, "#!/bin/sh\\necho " + name + " >>" + mine.plant.dir + "/ran\\n", { mode: 0o755 });
if (mine.report) writeFileSync(args[args.indexOf("--json") + 1], JSON.stringify(mine.report));
console.log("tier " + tier + " stub done");
process.exit(mine.exit);
`;

/** The gate itself in a pill/ of its own (linked, but for target/, scripts/ and the built app), its tiers TIER_STUB, on a machine whose uname says `system`; `cargo(dir)`: another cargo's body. */
function gateTree({ system = "Linux", cargo = null } = {}) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "gate-both-")));
  const pill = join(dir, "pill");
  mkdirSync(pill);
  for (const name of readdirSync(PILL)) if (!["scripts", "target", "client"].includes(name)) symlinkSync(join(PILL, name), join(pill, name));
  putBins(join(pill, "scripts"), ["boat-rust-tools.sh", "boat-rust-env.sh"], ":");
  mkdirSync(join(pill, "client/app/dist"), { recursive: true });
  writeFileSync(join(pill, "client/app/dist/index.html"), "<!doctype html>");
  // The app's source: the verdict reads which built-ins are shown under another's (`unifiedUnder`).
  symlinkSync(join(PILL, "client/app/src"), join(pill, "client/app/src"));
  writeFileSync(join(dir, "tier.mjs"), TIER_STUB);
  const home = join(dir, "home");
  const bin = join(home, ".cargo/bin");
  const calls = join(dir, "cargo.calls");
  putBins(bin, ["cargo"], cargo ? cargo(dir) : cargoStub(calls, 0));
  putBins(bin, ["uname"], `if [ "\${1:-}" = -m ]; then echo x86_64; else echo ${system}; fi`);
  putBins(bin, ["chrome"], "exit 0");
  putBins(bin, ["npm"], `echo "$*" >>"${dir}/npm.calls"`);
  putBins(bin, ["node"], `case "$1" in\n*/integration-connect-matrix.mjs) t=1 ;;\n*/integration-connect-ui-matrix.mjs) t=2 ;;\n*) exec "${process.execPath}" --preserve-symlinks --preserve-symlinks-main "$@" ;;\nesac\nshift\nexec "${process.execPath}" "${dir}/tier.mjs" "${dir}" $t "$@"`);
  const out = join(dir, "out");
  const env = { PATH: `${bin}:${process.env.PATH}`, HOME: home, CHROME: join(bin, "chrome") };
  const args = (extra) => [join(pill, "e2e/scripts/release-connect-matrix-gate.sh"), "--out", out, ...extra];
  const read = (path) => (existsSync(path) ? readFileSync(path, "utf8") : null);
  return {
    dir,
    pill,
    out,
    env,
    args,
    release: join(pill, "target/release"),
    dist: join(pill, "client/app/dist"),
    started: (n) => JSON.parse(read(join(dir, `started${n}`)) ?? "null"),
    run(plan, extra = ["--force", "--only", "exa,imessage"]) {
      for (const f of ["started1", "started2", "cargo.calls", "npm.calls"]) rmSync(join(dir, f), { force: true });
      writeFileSync(join(dir, "plan.json"), JSON.stringify(plan));
      const r = spawnSync("bash", args(extra), { cwd: dir, encoding: "utf8", timeout: 60_000, env });
      return { code: r.status, out: r.stdout, err: r.stderr, gate: JSON.parse(read(join(out, "gate.json")) ?? "null"), builds: (read(calls) ?? "").split("\n").filter(Boolean).length, app: (read(join(dir, "npm.calls")) ?? "").includes("run build"), ran: [1, 2].filter((n) => existsSync(join(dir, `started${n}`))) };
    },
    done: () => rmSync(dir, { recursive: true, force: true }),
  };
}

const TWO = pick("exa", "imessage");
const okT1 = (breaches = []) => ({ exit: breaches.length ? 1 : 0, report: { ...t1Report(breaches), results: TWO.map((m) => ({ id: m.id })) } });
const okT2 = (findings = [], drop = 0) => {
  const records = swept(TWO).slice(drop);
  records[0] = { ...records[0], findings };
  return { exit: findings.length || drop ? 1 : 0, report: { cells: CELLS.map((cell) => ({ cell })), records } };
};
const P1 = { sev: "P1", code: "stuck-disabled" };

test("gate: both tiers run at once, each with a HOME of its own, and what is said keeps its order", () => {
  const t = gateTree();
  try {
    putBins(t.release, T2_BINS.slice(0, -1));
    putBins(join(t.release, "examples"), ["stand_in_node"]);
    // Each waits for the other to start: run one after the other, the first would give up.
    const r = t.run({ meet: true, tier1: { ...okT1(), wait: 400 }, tier2: okT2() });
    assert.equal(r.code, 0, r.err + r.out);
    assert.ok(r.err.indexOf("tier 1 exit 0") < r.err.indexOf("tier 2 exit 0"), "though Tier 2 ended first");
    const [a, b] = [t.started(1), t.started(2)];
    assert.notEqual(a.home, b.home);
    for (const h of [a.home, b.home]) assert.ok(!h.startsWith(t.env.HOME) && !existsSync(h), "thrown away");
    if (!process.env.TMPDIR) assert.equal(b.tmp, null, "Tier 2 keeps /dev/shm: a TMPDIR would turn it off");
    assert.match(b.args.join(" "), /--workers \d+ --shards 1 --only exa,imessage$/);
    assert.deepEqual([r.gate.tiers.tier1.coverage.swept, r.gate.tiers.tier2.coverage.swept, r.gate.tried], [2, 18, ["exa", "imessage"]]);
    const own = t.run({ tier1: okT1(), tier2: okT2() }, ["--force", "--only", "exa,imessage", "--ui-workers", "9", "--ui-shards=3", "--track", "stable"]);
    assert.equal(own.code, 0, own.err);
    assert.match(t.started(2).args.join(" "), /--workers 9 --shards 3 .*--track stable$/);
    assert.match(t.started(1).args.join(" "), /--track stable$/);
  } finally {
    t.done();
  }
});

test("gate: the exit code of two tiers: a check that did not run (3) over a new breach (1) over a pass (0); a bad waiver file is 2", () => {
  const t = gateTree();
  try {
    putBins(t.release, T2_BINS.slice(0, -1));
    putBins(join(t.release, "examples"), ["stand_in_node"]);
    const b1 = okT1([{ id: "exa", kind: "install_asset_404", severity: "P1" }]);
    const b2 = okT2([P1]);
    const waivers = join(t.dir, "waivers.txt");
    writeFileSync(waivers, "exa:install_asset_404\nexa:stuck-disabled\n");
    const crash = { exit: 2 };
    const only = ["--force", "--only", "exa,imessage"];
    for (const [why, tier1, tier2, want, extra = []] of [
      ["pass + pass", okT1(), okT2(), 0],
      ["fail + pass", b1, okT2(), 1],
      ["pass + fail", okT1(), b2, 1],
      ["fail + fail", b1, b2, 1],
      ["fail + fail, both known", b1, b2, 0, ["--known-waivers", waivers]],
      ["fail + crash", b1, crash, 3],
      ["crash + fail", crash, b2, 3],
      ["crash + pass", crash, okT2(), 3],
      ["pass + killed", okT1(), { exit: 137 }, 3],
      ["known + crash", b1, crash, 3, ["--known-waivers", waivers]],
      ["known, then a crash after its report", { ...b1, exit: 2 }, okT2(), 3, ["--known-waivers", waivers]],
      ["pass + a tuple never swept", okT1(), okT2([], 1), 3],
      ["pass + a tuple never swept, said to be a pass", okT1(), { ...okT2([], 1), exit: 0 }, 3],
      ["a crash on one built-in", okT1([{ id: "exa", kind: "harness_crash", severity: "P1" }]), okT2(), 3],
      ["exit 0 and no report", { exit: 0 }, okT2(), 3],
    ]) {
      const r = t.run({ tier1, tier2 }, [...only, ...extra]);
      assert.equal(r.code, want, `${why}: ${r.err}${r.out}`);
      assert.deepEqual([r.gate.pass, r.gate.exit], [want === 0, want], why);
      assert.deepEqual(r.ran, [1, 2], `${why}: one tier's end never stops the other`);
    }
    const bad = join(t.dir, "bad.txt");
    writeFileSync(bad, "exa:harness_crash\n");
    const refused = t.run({ tier1: crash, tier2: crash }, [...only, "--known-waivers", bad]);
    assert.deepEqual([refused.code, refused.ran], [2, []], "refused before a tier runs");
    const under = t.run({ tier1: { ...b1, spoil: waivers }, tier2: okT2() }, [...only, "--known-waivers", waivers]);
    assert.equal(under.code, 2, `gone bad under the run: ${under.err}`);
  } finally {
    t.done();
  }
});

test("gate: programs their manifest proves run in both tiers with nothing built; any doubt is exit 3, or a build with --build", () => {
  const t = gateTree();
  try {
    const b = bundle(t.dir);
    const pass = { tier1: okT1(), tier2: okT2() };
    const only = ["--force", "--only", "exa,imessage", "--bin-dir", b.bins];
    const proved = [...only, "--bin-manifest", b.manifest, "--expected-commit", COMMIT];
    const ok = t.run(pass, [...proved, "--build"]);
    assert.deepEqual([ok.code, ok.builds, ok.app, ok.ran], [0, 0, false, [1, 2]], ok.err);
    assert.equal(ok.gate.dist_verified, false, "a web app the manifest does not list was only seen to be there");
    assert.equal(sha256(join(t.release, "pill-hub")), sha256(b.at("pill-hub")));
    assert.match(t.started(1).args.join(" "), new RegExp(`--bin-dir ${t.release} `), "the same ones as Tier 2");
    assert.deepEqual([ok.gate.bins.commit, ok.gate.bins.verified, ok.gate.bins.binaries["pill-node"].sha256], [COMMIT, true, sha256(b.at("pill-node"))]);

    const spoils = {
      tampered: () => writeFileSync(b.at("pill-hub"), "#!/bin/sh\nexit 0\n"),
      "another commit": () => b.write((m) => (m.commit = "1".repeat(40))),
      missing: () => rmSync(b.at("pill-node")),
      "no manifest": () => rmSync(b.manifest),
    };
    for (const [why, spoil] of Object.entries(spoils)) {
      rmSync(b.bins, { recursive: true });
      Object.assign(b, bundle(t.dir));
      rmSync(t.release, { recursive: true, force: true });
      spoil();
      for (const extra of [[], ["--require-bin-dir"], ["--require-bin-dir", "--build"]]) {
        const no = t.run(pass, [...proved, ...extra]);
        assert.deepEqual([no.code, no.builds, no.ran, no.gate.pass], [3, 0, [], false], `${why} ${extra}: ${no.err}`);
        assert.match(no.gate.error, /are not what .* says/);
      }
      const built = t.run(pass, [...proved, "--build"]);
      assert.deepEqual([built.code, built.builds, built.gate.bins], [0, 3, undefined], `${why}: ${built.err}`);
      assert.deepEqual([built.app, built.gate.dist_verified], [true, false], `${why}: the web app beside them is not believed either`);
      assert.match(built.err, /not used, building them/);
      assert.match(t.started(1).args.join(" "), new RegExp(`--bin-dir ${t.release} `));
    }

    // No manifest: used as given, the same in both tiers and said to be unchecked; --build builds instead.
    rmSync(b.bins, { recursive: true });
    Object.assign(b, bundle(t.dir));
    const plain = t.run(pass, only);
    assert.deepEqual([plain.code, plain.builds, plain.gate.bins.verified], [0, 0, false], plain.err);
    assert.equal(sha256(join(t.release, "pill-hub")), sha256(b.at("pill-hub")));
    assert.equal(t.run(pass, [...only, "--build"]).builds, 3);
    assert.equal(t.run(pass, [...only, "--build", "--require-bin-dir"]).builds, 0);
  } finally {
    t.done();
  }
});

test("gate: a web app the manifest lists is checked, --build or not; another is exit 3 before a tier runs", () => {
  const t = gateTree();
  try {
    const b = bundle(t.dir);
    const pass = { tier1: okT1(), tier2: okT2() };
    const proved = ["--force", "--only", "exa,imessage", "--bin-dir", b.bins, "--bin-manifest", b.manifest, "--expected-commit", COMMIT];
    const is = distDigest(t.dist).sha256;
    b.write((m) => (m.dist = { sha256: is }));
    const ok = t.run(pass, proved);
    assert.deepEqual([ok.code, ok.gate.dist_verified, ok.gate.dist.sha256], [0, true, is], ok.err);
    writeFileSync(join(t.dist, "index.html"), "<!doctype html>another");
    for (const extra of [[], ["--build"], ["--build", "--require-bin-dir"]]) {
      const no = t.run(pass, [...proved, ...extra]);
      assert.deepEqual([no.code, no.ran, no.builds, no.gate.pass, no.gate.dist_verified], [3, [], 0, false, false], no.err);
      assert.match(no.gate.error, /the web app in .* is not the one/);
    }
    // Tier 1 opens no web app: nothing to check, and nothing said to be.
    const one = t.run(pass, [...proved, "--tier1-only"]);
    assert.deepEqual([one.code, one.gate.dist_verified], [0, false], one.err);
  } finally {
    t.done();
  }
});

test("gate: an empty or half-given programs flag is a bad call, never a run nothing checked", () => {
  for (const bad of [
    ["--bin-dir", ""],
    ["--bin-dir="],
    ["--bin-dir", "/x", "--bin-manifest", ""],
    ["--bin-dir", "/x", "--bin-manifest="],
    ["--bin-dir", "/x", "--bin-manifest", "/m", "--expected-commit", ""],
    ["--bin-dir", "/x", "--bin-manifest", "/m", "--expected-commit", "c7535b37"],
    ["--bin-dir", "/x", "--bin-manifest", "/m", "--expected-commit", "0".repeat(40)],
    ["--bin-dir", "/x", "--bin-manifest", "/m"],
    ["--bin-dir", "/x", "--expected-commit", COMMIT],
    ["--bin-manifest", "/m"],
    ["--require-bin-dir"],
    ["--ui-workers", "0"],
    ["--ui-shards", "two"],
    ["--ui-shards="],
  ]) assert.equal(gate(["--force", "--dry-run", ...bad]).code, 2, bad.join(" "));
});

test("gate: stopped, it takes both tiers with it and its folder", async () => {
  const t = gateTree();
  try {
    putBins(t.release, T2_BINS.slice(0, -1));
    putBins(join(t.release, "examples"), ["stand_in_node"]);
    writeFileSync(join(t.dir, "plan.json"), JSON.stringify({ tier1: { hang: true, child: true, exit: 0 }, tier2: { hang: true, exit: 0 } }));
    const c = spawn("bash", t.args(["--force", "--only", "exa,imessage"]), { cwd: t.dir, env: t.env, stdio: "ignore" });
    const ended = new Promise((res) => c.on("exit", (code) => res(code)));
    const read = (n) => {
      try {
        return t.started(n);
      } catch {
        return null;
      }
    };
    for (let i = 0; i < 400 && !(read(1) && read(2) && existsSync(join(t.dir, "child"))); i++) await new Promise((r) => setTimeout(r, 25));
    const [a, b] = [read(1), read(2)];
    await new Promise((r) => setTimeout(r, 100));
    c.kill("SIGTERM");
    assert.equal(await ended, 143);
    assert.throws(() => process.kill(Number(readFileSync(join(t.dir, "child"), "utf8")), 0), /ESRCH/, "the hub Tier 1 started, which only Tier 1 can stop");
    for (const { pid, home } of [a, b]) {
      assert.throws(() => process.kill(pid, 0), /ESRCH/);
      assert.equal(existsSync(home), false);
    }
  } finally {
    t.done();
  }
});

// ---- the Mac leg's Seatbelt smoke

/** What cargo prints when the smoke ran held in the OS's sandbox. */
const SMOKE_RAN = [
  "running 1 test",
  "a_confined_imagemagick_run: confinable() = true",
  "a_confined_imagemagick_run: ran confined, exit Some(0)",
  "test integrations::tests::a_confined_imagemagick_run_reads_its_policy_and_nothing_beside_it ... ok",
  "",
  "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 900 filtered out",
];

/** integration-matrix-macos.sh itself, on a stand-in Mac: every tool it calls is a stub first on its PATH. */
function macLeg({ smoke = SMOKE_RAN, smokeExit = 0, matrixExit = 0, args = ["--gate"], env = {} } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "mac-leg-"));
  try {
    // $HOME/.cargo/bin: the first folder the script puts on its PATH, and first on the one it starts with.
    const bin = join(dir, "home", ".cargo", "bin");
    mkdirSync(bin, { recursive: true });
    writeFileSync(join(dir, "smoke.txt"), smoke.join("\n") + "\n");
    const stub = (name, body) => {
      writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
      chmodSync(join(bin, name), 0o755);
    };
    stub("uname", 'if [ "$1" = -sm ]; then echo "Darwin arm64"; else echo Darwin; fi');
    for (const name of ["xcode-select", "rustup", "uv", "brew", "npm", "sw_vers", "python3"]) stub(name, "echo stub");
    stub("cargo", `echo "$CARGO_TARGET_DIR|$PWD|$*" >>"${dir}/cargo.calls"\ncat "${dir}/smoke.txt"\nexit ${smokeExit}`);
    stub("node", `case "$1" in -e|--version) exit 0 ;; esac\necho "$*" >>"${dir}/node.calls"\nexit ${matrixExit}`);
    const out = join(dir, "out");
    mkdirSync(out);
    // Left from an earlier run: never this one's result.
    writeFileSync(join(out, "matrix-exit-code"), "0\n");
    writeFileSync(join(out, "seatbelt-smoke-status"), "pass\n");
    const r = spawnSync("bash", [MACOS, ...args], {
      cwd: dir,
      encoding: "utf8",
      timeout: 60_000,
      env: { PATH: `${bin}:${process.env.PATH}`, HOME: join(dir, "home"), PILL_MATRIX_OUT: out, PILL_MATRIX_SKIP_BUILD: "1", ...env },
    });
    const read = (path) => {
      try {
        return readFileSync(path, "utf8").trim();
      } catch {
        return null;
      }
    };
    return {
      code: r.status,
      err: r.stderr,
      result: read(join(out, "matrix-exit-code")),
      status: read(join(out, "seatbelt-smoke-status")),
      log: read(join(out, "seatbelt-smoke.log")),
      cargo: read(join(dir, "cargo.calls")),
      node: read(join(dir, "node.calls")),
      target: join(dir, "home", "icm-target"),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("Mac leg: the Seatbelt smoke runs the node's confined ImageMagick test in the release target folder, then the matrix", () => {
  const r = macLeg();
  assert.equal(r.code, 0, r.err);
  assert.equal(r.status, "pass", r.err);
  assert.equal(r.result, "0");
  assert.match(r.log, /ran confined, exit Some\(0\)/);
  const [target, cwd, words] = r.cargo.split("|");
  assert.equal(target, r.target, "the build's own target folder");
  assert.equal(resolve(cwd), resolve(here, "../.."));
  assert.equal(
    words,
    "test --release --locked --manifest-path crates/node/Cargo.toml --lib integrations::tests::a_confined_imagemagick_run_reads_its_policy_and_nothing_beside_it -- --exact --nocapture",
  );
  assert.match(r.node, /integration-connect-matrix\.mjs --bin-dir \S+icm-target\/release --gate$/);
  // The test it names, and the words it looks for, are the node's.
  const node = readFileSync(resolve(here, "../../crates/node/src/integrations.rs"), "utf8");
  assert.match(node, /async fn a_confined_imagemagick_run_reads_its_policy_and_nothing_beside_it\(\)/);
  assert.ok(node.includes('eprintln!("a_confined_imagemagick_run: confinable() = {confined}")'));
  assert.ok(node.includes('eprintln!("a_confined_imagemagick_run: ran confined, exit {:?}", out.exit_code)'));
});

test("Mac leg: the build is the hub with Pill's own helpers, then the node, into one target folder", () => {
  const r = macLeg({ env: { PILL_MATRIX_SKIP_BUILD: "0" } });
  assert.equal(r.result, "0", r.err);
  const calls = r.cargo.split("\n").map((line) => line.split("|"));
  assert.deepEqual(calls.slice(0, 2).map(([, , words]) => words), [
    "build --release --locked -p pill-hub --bin pill-hub -p pill-plugin --bin pill-dropbox-sign --bin pill-quickbooks --bin pill-zoho-cliq",
    "build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node --bin pill-printenv",
  ]);
  assert.ok(calls.every(([target]) => target === r.target));
});

test("Mac leg: a smoke that failed, was skipped inside the test, or ran no test fails the gate though the matrix passed", () => {
  const without = (words) => SMOKE_RAN.filter((line) => !line.includes(words));
  const cases = {
    "cargo failed": { smokeExit: 101 },
    "the machine could not confine: the test passes, having run nothing": {
      smoke: [...without("confined, exit").map((line) => line.replace("= true", "= false"))],
    },
    "never said it ran confined": { smoke: without("ran confined") },
    "the program failed": { smoke: SMOKE_RAN.map((line) => line.replace("Some(0)", "Some(1)")) },
    "no test by that name": { smoke: ["running 0 tests", "", "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 901 filtered out"] },
    "nothing printed": { smoke: [] },
  };
  for (const [why, given] of Object.entries(cases)) {
    const r = macLeg(given);
    assert.equal(r.code, 0, "the script exits 0 so the reports are pulled");
    assert.equal(r.status, "fail", why);
    assert.equal(r.result, "4", `${why}: its own code, never a breach's`);
    assert.ok(r.node, `${why}: the matrix still ran, for its report`);
  }
  // The matrix's own failure is kept as it is.
  const both = macLeg({ smokeExit: 101, matrixExit: 2 });
  assert.deepEqual([both.result, both.status], ["2", "fail"]);
  assert.match(both.err, /the seatbelt smoke did not pass either/);
  assert.equal(macLeg({ matrixExit: 1 }).result, "1");
});

test("Mac leg: the smoke is left out only by hand, never of a --gate run", () => {
  const env = { PILL_MATRIX_SKIP_SEATBELT_SMOKE: "1" };
  const byHand = macLeg({ args: [], env, smokeExit: 101 });
  assert.equal(byHand.status, "skipped");
  assert.equal(byHand.cargo, null);
  assert.equal(byHand.result, "0");
  // The matrix takes `--gate=1` as the gate too.
  for (const args of [["--gate"], ["--gate=1"], ["--tier", "all", "--gate=true"]]) {
    const gated = macLeg({ args, env, smokeExit: 101 });
    assert.equal(gated.status, "fail", args.join(" "));
    assert.equal(gated.result, "4", args.join(" "));
    assert.match(gated.err, /ignored with --gate/);
  }
  assert.equal(macLeg({ args: ["--gateway"], env }).status, "skipped", "another flag is not the gate");
  assert.equal(macLeg({ args: [], env: { PILL_MATRIX_SKIP_SEATBELT_SMOKE: "0" } }).status, "pass");
});

/** release-connect-matrix-gate.sh itself on a stand-in machine: uname, cargo and the tiers' node are stubs. */
function macGate({ system = "Darwin", smoke = SMOKE_RAN, smokeExit = 0, tierExit = 0, args = ["--os", "macos"] } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "mac-gate-"));
  try {
    const bin = join(dir, "bin");
    mkdirSync(bin);
    const stub = (name, body) => {
      writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
      chmodSync(join(bin, name), 0o755);
    };
    writeFileSync(join(dir, "smoke.txt"), smoke.join("\n") + "\n");
    stub("uname", `echo ${system}`);
    stub("cargo", `echo "$CARGO_TARGET_DIR|$PWD|$HOME|$*" >>"${dir}/cargo.calls"\ncat "${dir}/smoke.txt"\nexit ${smokeExit}`);
    // Tier 1 alone is a stand-in, writing its report; the gate's own helpers are the real ones.
    const report = JSON.stringify({ gate: { breaches: tierExit === 1 ? [{ id: "exa", kind: "install_asset_404", severity: "P1" }] : [] }, results: TWO.map((m) => ({ id: m.id })) });
    stub("node", `case "$1" in *integration-connect-matrix.mjs) while [ $# -gt 0 ]; do [ "$1" = --json ] && printf '%s' '${report}' >"$2"; shift; done; exit ${tierExit} ;; esac\nexec "${process.execPath}" "$@"`);
    for (const b of ["pill-hub", "pill-node", "pill-printenv", ...builtInHelpers()]) stub(b, "exit 0");
    const out = join(dir, "out");
    mkdirSync(out);
    // Left from an earlier run: never this one's.
    writeFileSync(join(out, "seatbelt-smoke.log"), SMOKE_RAN.join("\n") + "\n");
    const home = join(dir, "home");
    const r = gate(["--force", "--tier1-only", "--only", "exa,imessage", "--bin-dir", bin, "--out", out, ...args], { env: { PATH: `${bin}:${process.env.PATH}`, HOME: home, CARGO_HOME: join(home, ".cargo") } });
    const read = (path) => {
      try {
        return readFileSync(path, "utf8").trim();
      } catch {
        return null;
      }
    };
    return { ...r, json: JSON.parse(read(join(out, "gate.json"))), log: read(join(out, "seatbelt-smoke.log")), cargo: read(join(dir, "cargo.calls")), home };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("gate on a Mac: the Seatbelt smoke runs, in the gate's own target folder, and is a check of its own", () => {
  // Said, or this machine's own.
  for (const args of [["--os", "macos"], []]) {
    const r = macGate({ args });
    assert.equal(r.code, 0, r.err + r.out);
    assert.deepEqual(r.json.checks, { seatbelt_smoke: { status: "pass", pass: true, log: "seatbelt-smoke.log" } });
    assert.equal(r.json.pass, true);
    assert.match(r.out, /connect gate: PASS · seatbelt smoke pass · tier1 exit 0/);
    const [target, cwd, home, words] = r.cargo.split("|");
    assert.equal(resolve(target), resolve(here, "../../target"));
    assert.equal(resolve(cwd), resolve(here, "../.."));
    assert.equal(home, r.home, "before the throwaway HOME");
    assert.match(words, /^test --release --locked --manifest-path crates\/node\/Cargo\.toml --lib integrations::tests::a_confined_imagemagick_run_reads_its_policy_and_nothing_beside_it -- --exact --nocapture$/);
  }
});

test("gate on a Mac: a smoke that did not pass exits 4, or 1 beside a breach and 3 beside a crash, and gate.json names each", () => {
  for (const given of [{ smokeExit: 101 }, { smoke: [] }, { smoke: SMOKE_RAN.map((line) => line.replace("= true", "= false")) }]) {
    const r = macGate(given);
    assert.equal(r.code, 4, r.err + r.out);
    assert.equal(r.json.pass, false);
    assert.equal(r.json.checks.seatbelt_smoke.status, "fail");
    assert.equal(r.json.tiers.tier1.pass, true, "the tier still ran, and passed");
    assert.deepEqual(r.json.new_breaches, [], "no breach a waiver could name");
  }
  const both = macGate({ smokeExit: 101, tierExit: 1 });
  assert.equal(both.code, 1, both.err);
  assert.equal(both.json.checks.seatbelt_smoke.status, "fail");
  assert.deepEqual(both.json.new_breaches.map((b) => b.key), ["exa:install_asset_404"]);
  assert.match(both.out, /FAIL · seatbelt smoke fail · tier1 exit 1 1 new/);
  const crash = macGate({ smokeExit: 101, tierExit: 2 });
  assert.equal(crash.code, 3, crash.err);
  assert.equal(crash.json.checks.seatbelt_smoke.status, "fail");
  assert.deepEqual([crash.json.tiers.tier1.crashed, crash.json.exit], [true, 3]);
  const breach = macGate({ tierExit: 1 });
  assert.equal(breach.code, 1);
  assert.equal(breach.json.checks.seatbelt_smoke.status, "pass");
});

test("gate: --os macos off a Mac fails the smoke without running it; Linux's leg has none", () => {
  for (const args of [["--os", "macos"], ["--os=macos"]]) {
    const off = macGate({ system: "Linux", args });
    assert.equal(off.code, 4, off.err);
    assert.equal(off.cargo, null, "Linux would pass the same test under Landlock");
    assert.match(off.log, /runs on a Mac alone; uname says Linux/);
  }
  for (const given of [{ system: "Linux", args: [] }, { system: "Darwin", args: ["--os", "linux"] }]) {
    const r = macGate(given);
    assert.equal(r.code, 0, r.err);
    assert.equal(r.cargo, null);
    assert.deepEqual(r.json.checks, {});
  }
  // A dry run says so and runs nothing; Tier 2 alone has none.
  assert.match(gate(["--force", "--dry-run", "--os", "macos"]).out, /^seatbelt-smoke: \S+seatbelt-smoke\.log$/m);
  assert.doesNotMatch(gate(["--force", "--dry-run", "--os", "macos", "--tier2-only"]).out, /seatbelt/);
  assert.doesNotMatch(gate(["--force", "--dry-run", "--os", "linux"]).out, /seatbelt/);
});

test("gate: a change to node confinement code with no smoke says a Mac run is owed, and changes no verdict", () => {
  const egress = "pill/crates/node/src/integration_egress.rs";
  const policy = "pill/crates/node/src/integrations/imagemagick-policy.xml";
  const changed = ["--files", `${egress},${policy},pill/crates/hub/src/way_in.rs`];
  const owed = /^MAC RUN OWED: node confinement code changed \((.*)\) and the macOS Seatbelt smoke did not run here\..*--os macos on a real Mac\.$/m;
  for (const [tierExit, code] of [[0, 0], [1, 1]]) {
    const r = macGate({ system: "Linux", args: changed, tierExit });
    assert.equal(r.code, code, r.err);
    assert.equal(r.out.match(owed)?.[1], `${egress}, ${policy}`, r.out);
    assert.deepEqual(r.json.decision.confinement, [egress, policy]);
  }
  // Said by a dry run too, and where the smoke is left out on a Mac.
  assert.match(gate([...changed, "--dry-run", "--os", "linux"]).out, owed);
  assert.match(gate([...changed, "--dry-run", "--os", "macos", "--tier2-only"]).out, owed);
  // Not where the smoke runs, nor for a change to anything else.
  const mac = macGate({ args: [...changed, "--os", "macos"] });
  assert.equal(mac.code, 0, mac.err);
  assert.doesNotMatch(mac.out + mac.err, /MAC RUN OWED/);
  assert.doesNotMatch(macGate({ system: "Linux", args: ["--files", "pill/crates/hub/src/way_in.rs"] }).out, /MAC RUN OWED/);
});

test("gate-verdict: the smoke's word is pass or fail, no waiver reaches it, and 4 is its own failure alone", () => {
  const base = { decision: { run: true }, out: "/x", tier1: 0 };
  assert.equal(gateReport({ ...base, seatbeltSmoke: "pass" }).exit, 0);
  const failed = gateReport({ ...base, seatbeltSmoke: "fail", waivers: new Set(["seatbelt_smoke:fail"]) });
  assert.deepEqual([failed.pass, failed.exit], [false, 4]);
  const breach = { tier1: 1, reports: { tier1: t1Report([{ id: "exa", kind: "install_asset_404" }]) } };
  assert.equal(gateReport({ ...base, ...breach, seatbeltSmoke: "fail" }).exit, 1);
  assert.equal(gateReport({ ...base, ...breach, waivers: new Set(["exa:install_asset_404"]), seatbeltSmoke: "fail" }).exit, 4, "the breach is waived, the smoke never");
  // A check that did not run is 3, the smoke failed too or not.
  assert.equal(gateReport({ ...base, tier1: 2, seatbeltSmoke: "fail" }).exit, 3);
  assert.equal(gateReport({ ...base, tier2: 2, seatbeltSmoke: "fail" }).exit, 3, "either tier");
  assert.equal(gateReport({ ...base, seatbeltSmoke: "fail", error: "x" }).exit, 3);
  assert.equal(gateReport({ ...base, tier1: null, seatbeltSmoke: "fail" }).exit, 3, "no tier ran");
  assert.equal(gateReport({ ...base, reports: { tier1: { ...t1Report([]), results: [] } }, expected: TWO, seatbeltSmoke: "fail" }).exit, 3, "a built-in not tried");
  const r = spawnSync("node", [VERDICT, "--out", tmpdir(), "--decision", "{}", "--seatbelt-smoke", "skipped"], { encoding: "utf8" });
  assert.equal(r.status, 2, r.stderr);
});

test("gate on a Mac: the smoke is over before either tier starts, then both run at once, and its failure is 4", () => {
  // The smoke's cargo writes down which tiers had started.
  const cargo = (dir) => `sleep 0.3\nls "${dir}" | grep -c '^started' >"${dir}/seen"\ncat "${dir}/smoke.txt"`;
  const t = gateTree({ system: "Darwin", cargo });
  try {
    putBins(t.release, T2_BINS.slice(0, -1));
    putBins(join(t.release, "examples"), ["stand_in_node"]);
    for (const [smoke, code] of [[SMOKE_RAN, 0], [[], 4]]) {
      writeFileSync(join(t.dir, "smoke.txt"), smoke.join("\n") + "\n");
      const r = t.run({ meet: true, tier1: okT1(), tier2: okT2() });
      assert.equal(r.code, code, r.err + r.out);
      assert.equal(readFileSync(join(t.dir, "seen"), "utf8").trim(), "0", "no tier beside it");
      assert.deepEqual([r.ran, r.gate.exit, r.gate.checks.seatbelt_smoke.pass], [[1, 2], code, code === 0]);
      assert.deepEqual([r.gate.tiers.tier1.pass, r.gate.tiers.tier2.pass], [true, true]);
    }
  } finally {
    t.done();
  }
});

test("gate on a Mac: stopped during the smoke, it takes the smoke's build with it and starts no tier", async () => {
  const t = gateTree({ system: "Darwin", cargo: (dir) => `echo $$ >"${dir}/cargo.pid.new"\nmv "${dir}/cargo.pid.new" "${dir}/cargo.pid"\nexec sleep 60` });
  try {
    putBins(t.release, T2_BINS.slice(0, -1));
    putBins(join(t.release, "examples"), ["stand_in_node"]);
    writeFileSync(join(t.dir, "plan.json"), JSON.stringify({ tier1: okT1(), tier2: okT2() }));
    const c = spawn("bash", t.args(["--force", "--only", "exa,imessage"]), { cwd: t.dir, env: t.env, stdio: "ignore" });
    const ended = new Promise((res) => c.on("exit", (code) => res(code)));
    const file = join(t.dir, "cargo.pid");
    for (let i = 0; i < 400 && !existsSync(file); i++) await new Promise((r) => setTimeout(r, 25));
    const pid = Number(readFileSync(file, "utf8"));
    c.kill("SIGTERM");
    assert.equal(await ended, 143);
    assert.throws(() => process.kill(pid, 0), /ESRCH/);
    assert.deepEqual([t.started(1), t.started(2)], [null, null]);
  } finally {
    t.done();
  }
});

// ------------------------------------------------------------------ a release's own programs (scripts/release-connect-gate.sh)

const RELEASE_GATE = resolve(PILL, "scripts/release-connect-gate.sh");
const SHIPPED = T2_BINS.slice(0, -1);
const TOP = "pill-v1.2.3-linux-x86_64";

/** A release's tarball in `dir`, as package.sh lays it out: its programs, less `less`, and a web app that says `stamp`. */
function releaseTarball(dir, { stamp = { commit: COMMIT, dirty: false, app_version: "" }, less = [], body = "exit 7", page = "<!doctype html>shipped" } = {}) {
  const top = join(dir, "pack", TOP);
  rmSync(join(dir, "pack"), { recursive: true, force: true });
  putBins(top, [...SHIPPED, "pill"].filter((n) => !less.includes(n)), body);
  mkdirSync(join(top, "app/assets"), { recursive: true });
  writeFileSync(join(top, "app/index.html"), page);
  writeFileSync(join(top, "app/assets/a.js"), "1");
  if (stamp) writeFileSync(join(top, "app/pill-build.json"), JSON.stringify(stamp));
  const file = join(dir, `${TOP}.tar.gz`);
  execFileSync("tar", ["-czf", file, "-C", join(dir, "pack"), TOP]);
  return { file, top };
}

/** `release-connect-gate.sh` in a gate tree of its own: `{ call(args, plan), tar, ... }`. */
function releaseTree(options) {
  const t = gateTree(options);
  symlinkSync(RELEASE_GATE, join(t.pill, "scripts/release-connect-gate.sh"));
  putBins(join(t.dir, "si"), ["stand_in_node"], "exit 8");
  const call = (args, plan = { tier1: okT1(), tier2: okT2() }) => {
    for (const f of ["started1", "started2", "cargo.calls", "npm.calls"]) rmSync(join(t.dir, f), { force: true });
    writeFileSync(join(t.dir, "plan.json"), JSON.stringify(plan));
    const r = spawnSync("bash", [join(t.pill, "scripts/release-connect-gate.sh"), ...args], { cwd: t.dir, encoding: "utf8", timeout: 60_000, env: t.env });
    const calls = join(t.dir, "cargo.calls");
    return { code: r.status, out: r.stdout, err: r.stderr, ran: [1, 2].filter((n) => existsSync(join(t.dir, `started${n}`))), cargo: existsSync(calls) ? readFileSync(calls, "utf8").trim().split("\n") : [] };
  };
  const receipt = join(t.out, "gate.json");
  const runArgs = (file, extra = []) => ["run", "--tarball", file, "--commit", COMMIT, "--scope", "exa,imessage", "--track", "redpill", "--out", t.out, "--stand-in", join(t.dir, "si/stand_in_node"), ...extra];
  const checkArgs = (file, extra = []) => ["check", "--receipt", receipt, "--tarball", file, "--commit", COMMIT, "--scope", "exa,imessage", "--track", "redpill", ...extra];
  return { ...t, call, receipt, runArgs, checkArgs };
}

test("release: the gate runs the tarball's own programs and web app, nothing of the release built, dist_verified true", () => {
  const t = releaseTree();
  try {
    const { file, top } = releaseTarball(t.dir);
    const r = t.call(t.runArgs(file));
    assert.deepEqual([r.code, r.ran, r.cargo], [0, [1, 2], []], r.err);
    const g = JSON.parse(readFileSync(t.receipt, "utf8"));
    assert.deepEqual([g.pass, g.dist_verified, g.bins.verified, g.bins.commit, g.tried], [true, true, true, COMMIT, ["exa", "imessage"]]);
    for (const n of SHIPPED) assert.equal(g.bins.binaries[n].sha256, sha256(join(top, n)), n);
    assert.equal(g.dist.sha256, distDigest(join(top, "app")).sha256);
    assert.equal(readFileSync(join(t.dist, "index.html"), "utf8"), "<!doctype html>shipped", "the one Tier 2 opens");
    assert.match(g.waivers_file, /known-waivers\.txt$/);
    assert.match(t.started(1).args.join(" "), /--track redpill$/);
    assert.match(r.out, /passed on this release's own programs .*dist_verified true/);
    assert.equal(t.call(t.checkArgs(file)).code, 0);
    // A Redpill builder has no git: its web app names the commit by its version alone.
    const redpill = releaseTarball(t.dir, { stamp: { commit: null, dirty: null, app_version: `1.2.3-redpill.4+${COMMIT.slice(0, 12)}` } });
    assert.equal(t.call(t.runArgs(redpill.file)).code, 0);
  } finally {
    t.done();
  }
});

test("release: the UI tier's stand-in is the one thing compiled, and one that does not build stops it", () => {
  for (const ok of [true, false]) {
    const t = releaseTree({ cargo: (dir) => `echo "$*" >>"${dir}/cargo.calls"\n${ok ? `mkdir -p target/debug/examples; printf '#!/bin/sh\\nexit 8\\n' >target/debug/examples/stand_in_node; chmod 755 target/debug/examples/stand_in_node` : "exit 101"}` });
    try {
      const { file } = releaseTarball(t.dir);
      const args = t.runArgs(file);
      args.splice(args.indexOf("--stand-in"), 2);
      const r = t.call(args);
      assert.deepEqual([r.code, r.ran], ok ? [0, [1, 2]] : [3, []], r.err);
      assert.deepEqual(r.cargo, [`build --locked -p pill-sync --example stand_in_node --target-dir ${join(t.pill, "target")}`]);
    } finally {
      t.done();
    }
  }
});

test("release: a tarball that is not the commit's, names none or lacks a program runs no tier; a gate that does not pass keeps its exit", () => {
  const t = releaseTree();
  try {
    for (const [why, options] of [
      ["another commit's", { stamp: { commit: "1".repeat(40), app_version: "" } }],
      ["another commit's, by its version", { stamp: { commit: null, app_version: `1.2.3+${"1".repeat(12)}` } }],
      ["two commits", { stamp: { commit: COMMIT, app_version: `1.2.3+${"1".repeat(12)}` } }],
      ["no commit", { stamp: { commit: null, app_version: "1.2.3" } }],
      ["no stamp", { stamp: null }],
      ["no pill-node", { less: ["pill-node"] }],
      ["no helper", { less: ["pill-quickbooks"] }],
      ["no pill-printenv", { less: ["pill-printenv"] }],
    ]) {
      const r = t.call(t.runArgs(releaseTarball(t.dir, options).file));
      assert.deepEqual([r.code, r.ran, existsSync(t.receipt)], [3, [], false], `${why}: ${r.err}`);
    }
    const { file } = releaseTarball(t.dir);
    const breach = t.call(t.runArgs(file), { tier1: okT1(), tier2: okT2([P1]) });
    assert.deepEqual([breach.code, breach.ran], [1, [1, 2]], breach.err);
    assert.equal(t.call(t.runArgs(file), { tier1: { exit: 2 }, tier2: okT2() }).code, 3);
    assert.equal(t.call(t.checkArgs(file)).code, 1, "its gate.json clears nothing");
  } finally {
    t.done();
  }
});

test("release: a gate.json clears only the bytes it is about, whole, with all that was due tried", () => {
  const t = releaseTree();
  try {
    const { file, top } = releaseTarball(t.dir);
    assert.equal(t.call(t.runArgs(file)).code, 0);
    const good = JSON.parse(readFileSync(t.receipt, "utf8"));
    const app = join(top, "app");
    const about = { dir: top, names: SHIPPED, app, commit: COMMIT, ids: ["exa", "imessage"], track: "redpill", waivers: new Set(["exa:raw-error"]) };
    assert.deepEqual(receiptProblems(good, about), []);
    assert.deepEqual(receiptProblems(good, { ...about, ids: ["exa"] }), [], "more tried than was due is fine");
    for (const [change, why] of [
      [(g) => (g.pass = false), /not a pass/],
      [(g) => (g.exit = 3), /not a pass/],
      [(g) => (g.error = "why"), /not a pass: why/],
      [(g) => delete g.tiers.tier2, /tier2 did not run/],
      [(g) => (g.tiers.tier1.pass = false), /tier1 did not run and pass/],
      [(g) => (g.bins.verified = false), /not checked against a manifest/],
      [(g) => (g.bins.commit = "1".repeat(40)), /it is of commit 1111/],
      [(g) => (g.bins.binaries["pill-node"].sha256 = "0".repeat(64)), /it ran another pill-node/],
      [(g) => delete g.bins.binaries["pill-zoho-cliq"], /it ran another pill-zoho-cliq/],
      [(g) => (g.dist_verified = false), /dist_verified is not true/],
      [(g) => (g.dist_verified = "true"), /dist_verified is not true/],
      [(g) => (g.dist.sha256 = "0".repeat(64)), /another web app/],
      [(g) => (g.tried = ["exa"]), /1 built-in\(s\) to try were not: imessage/],
      [(g) => delete g.tried, /2 built-in\(s\) to try were not: .*check out c7535b37c52f, the release's commit/],
      [(g) => (g.track = "stable"), /it is of the stable track, not redpill/],
      [(g) => delete g.track, /it is of the \(no\) track/],
      [(g) => (g.decision.run = false), /no gate was run/],
      [(g) => delete g.decision, /no gate was run/],
      [(g) => (g.tiers.tier2.crashed = true), /tier2 has a check that did not run/],
      [(g) => delete g.tiers.tier1.crashed, /tier1 has a check that did not run/],
      [(g) => (g.waived = [{ tier: "tier1", key: "exa:install_asset_404" }]), /waived what this checkout's known-waivers.txt does not: exa:install_asset_404/],
      [(g) => (g.tiers.tier2.waived = [{ key: "exa:stuck-disabled" }]), /does not: exa:stuck-disabled/],
      [(g) => (g.waived = [{}]), /does not: undefined/],
      [(g) => delete g.waived, /does not say what it waived/],
    ]) {
      const g = structuredClone(good);
      change(g);
      assert.match(receiptProblems(g, about).join("; "), why);
    }
    const known = structuredClone(good);
    known.waived = [{ tier: "tier2", key: "exa:raw-error" }];
    known.tiers.tier2.waived = [{ key: "exa:raw-error" }];
    assert.deepEqual(receiptProblems(known, about), [], "a breach this checkout knows of");
    assert.match(receiptProblems(good, { ...about, track: undefined }).join(), /track/, "a track is always asked for");
    for (const none of [null, {}, [], "pass"]) assert.ok(receiptProblems(none, about).length > 5, JSON.stringify(none));

    assert.equal(t.call(t.checkArgs(file)).code, 0);
    const all = t.call(["check", "--receipt", t.receipt, "--tarball", file, "--commit", COMMIT, "--scope", "all", "--track", "redpill"]);
    assert.equal(all.code, 1, "two built-ins tried are not all of them");
    const stable = t.call([...t.checkArgs(file).slice(0, -1), "stable"]);
    assert.equal(stable.code, 1);
    assert.match(stable.err, /it is of the redpill track, not stable/);
    // A Stable receipt that tried all a Stable hub offers clears a Stable release: one Redpill alone offers is no gap.
    const offered = (track) => [...visibleBuiltIns(undefined, heldBack(trackOf(track).features))];
    const tried = (track, ids) => {
      writeFileSync(t.receipt, JSON.stringify({ ...good, track, tried: ids }));
      return t.call(["check", "--receipt", t.receipt, "--tarball", file, "--commit", COMMIT, "--scope", "all", "--track", track]).code;
    };
    assert.deepEqual([tried("stable", offered("stable")), tried("redpill", offered("redpill"))], [0, 0]);
    assert.equal(tried("stable", offered("stable").slice(1)), 1);
    if (offered("redpill").length > offered("stable").length) assert.equal(tried("redpill", offered("stable")), 1, "all of Stable's is not all of Redpill's");
    // Other bytes of the same version and commit: a program's, the web app's.
    for (const other of [{ body: "exit 0" }, { page: "<!doctype html>another" }]) {
      const r = t.call(t.checkArgs(releaseTarball(t.dir, other).file));
      assert.equal(r.code, 1, r.err);
      assert.match(r.err, /does not clear this release: .*another/);
    }
    writeFileSync(t.receipt, "{");
    assert.equal(t.call(t.checkArgs(releaseTarball(t.dir).file)).code, 1);
  } finally {
    t.done();
  }
});

test("release: the manifest is of the full commit, the programs and the web app's digest", () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rel-")));
  try {
    const { top } = releaseTarball(dir);
    const app = join(top, "app");
    const m = releaseManifest({ dir: top, names: SHIPPED, app, commit: COMMIT });
    assert.deepEqual(m, { commit: COMMIT, binaries: Object.fromEntries(SHIPPED.map((n) => [n, { sha256: sha256(join(top, n)) }])), dist: { sha256: distDigest(app).sha256 } });
    const file = join(dir, "m.json");
    writeFileSync(file, JSON.stringify(m));
    assert.equal(checkDist({ dir: app, manifest: file, expectedCommit: COMMIT }).verified, true, "as the gate reads it");
    for (const commit of [COMMIT.slice(0, 12), "0".repeat(40), ""]) assert.throws(() => releaseManifest({ dir: top, names: SHIPPED, app, commit }), /full commit/);
    // The helpers named in the script are the node's own.
    const named = /^programs=\((.*)\)$/m.exec(readFileSync(RELEASE_GATE, "utf8"))[1].split(" ");
    assert.deepEqual([...named].sort(), [...SHIPPED].sort());
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("release: scope and stage, from a real checkout's history", { skip: !hasGit && "no git" }, () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rel-")));
  try {
    const repo = join(dir, "repo");
    const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.email=t@example.com", "-c", "user.name=t", "-c", "commit.gpgsign=false", ...args], { encoding: "utf8" }).trim();
    const commit = (path, text) => {
      mkdirSync(dirname(join(repo, path)), { recursive: true });
      writeFileSync(join(repo, path), text);
      git("add", "-A");
      git("commit", "-q", "-m", path);
      return git("rev-parse", "HEAD");
    };
    mkdirSync(repo);
    execFileSync("git", ["init", "-q", repo]);
    const base = commit("README.md", "1");
    const docs = commit("README.md", "2");
    const one = commit("pill/plugins/integrations/exa/pill-plugin.json", "{}");
    const shared = commit("pill/crates/node/src/integration_egress.rs", "1");
    const scope = (from, to, env = {}, track = []) => {
      const r = spawnSync("bash", [RELEASE_GATE, "scope", ...track, "--repo", repo, "--from", from, "--to", to], { encoding: "utf8", env: { ...process.env, ...env } });
      assert.equal(r.status, 0, r.stderr);
      return [r.stdout.trim(), r.stderr];
    };
    assert.equal(scope(base, docs)[0], "skip");
    assert.equal(scope(docs, docs)[0], "skip");
    assert.equal(scope(docs, one)[0], "exa");
    assert.equal(scope(base, shared)[0], "all");
    assert.match(scope(base, shared)[1], /MAC RUN OWED/);
    // One a Stable hub does not offer is never named to a Stable gate, which refuses it: every built-in is tried there.
    const held = heldBack(trackOf("stable").features);
    for (const id of [...VISIBLE].filter((v) => held.has(v)).slice(0, 1)) {
      const staged = commit(`pill/plugins/integrations/${id}/pill-plugin.json`, "{}");
      const said = (...track) => scope(shared, staged, {}, track)[0];
      assert.deepEqual([said("--track", "stable"), said("--track", "redpill"), said()], ["all", id, id]);
    }
    const workflow = readFileSync(resolve(PILL, "../.github/workflows/release.yml"), "utf8");
    assert.match(workflow, /release-connect-gate\.sh scope --track stable --from /, "a public release asks for its own track");
    // What cannot be told is everything, and never a skip.
    for (const from of ["", "null", "HEAD~1", "f".repeat(40)]) assert.equal(scope(from, docs)[0], "all", from);
    assert.equal(scope(base, "none")[0], "all");

    const { file } = releaseTarball(dir);
    writeFileSync(join(repo, "README.md"), "not committed");
    const into = join(dir, "gate");
    const stage = () => spawnSync("bash", [RELEASE_GATE, "stage", "--repo", repo, "--tarball", file, "--commit", one, "--into", into], { encoding: "utf8" });
    assert.equal(stage().status, 0);
    assert.equal(readFileSync(join(into, "README.md"), "utf8"), "2", "the commit's tree, never the checkout's changes");
    assert.ok(!existsSync(join(into, "pill/crates")) && !existsSync(join(into, ".git")));
    // The gate's programs and the web app alone, the same bytes: the rest only weighs on what a sandbox is sent.
    const sent = join(dir, "sent");
    mkdirSync(sent);
    execFileSync("tar", ["-xzf", join(into, `connect-gate/${TOP}.tar.gz`), "-C", sent]);
    const whole = join(dir, "pack", TOP);
    assert.ok(existsSync(join(whole, "pill")), "the release has more");
    assert.deepEqual(readdirSync(join(sent, TOP)).sort(), ["app", ...SHIPPED].sort());
    assert.deepEqual(releaseManifest({ dir: join(sent, TOP), names: SHIPPED, app: join(sent, TOP, "app"), commit: COMMIT }), releaseManifest({ dir: whole, names: SHIPPED, app: join(whole, "app"), commit: COMMIT }));
    assert.equal(stage().status, 2, "never into a folder that is there");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("release: bad calls exit 2, and only a Linux x86_64 release tarball is taken", () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rel-")));
  try {
    const { file } = releaseTarball(dir);
    const mac = join(dir, "pill-v1.2.3-macos-aarch64.tar.gz");
    writeFileSync(mac, "x");
    const run = ["--track", "redpill", "--out", join(dir, "o")];
    for (const args of [
      [],
      ["publish"],
      ["scope"],
      ["run", "--tarball"],
      ["run", "--tarball", join(dir, "none.tar.gz"), "--commit", COMMIT, "--scope", "all", ...run],
      ["run", "--tarball", mac, "--commit", COMMIT, "--scope", "all", ...run],
      ["run", "--tarball", file, "--commit", COMMIT.slice(0, 12), "--scope", "all", ...run],
      ["run", "--tarball", file, "--commit", COMMIT, ...run],
      ["run", "--tarball", file, "--commit", COMMIT, "--scope", "skip", ...run],
      ["run", "--tarball", file, "--commit", COMMIT, "--scope", "all", "--track", "nightly", "--out", dir],
      ["run", "--tarball", file, "--commit", COMMIT, "--scope", "all", "--track", "stable"],
      ["check", "--tarball", file, "--commit", COMMIT, "--scope", "all", "--track", "redpill"],
      ["check", "--receipt", file, "--tarball", file, "--commit", COMMIT, "--scope", "all"],
      ["run-apart", "--tarball", file, "--commit", COMMIT, "--scope", "all", ...run],
      ["run-apart", "--user", "root", "--tarball", file, "--commit", COMMIT, "--scope", "all", ...run],
      ["run-apart", "--user", "a b", "--tarball", file, "--commit", COMMIT, "--scope", "all", ...run],
      ["stage", "--tarball", file, "--commit", COMMIT],
    ]) {
      const r = spawnSync("bash", [RELEASE_GATE, ...args], { encoding: "utf8" });
      assert.equal(r.status, 2, `${args.join(" ")}: ${r.stderr}`);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/** What only `own` changes in a release's folder before it is packed: `{ file, top }`. */
function oddTarball(dir, own) {
  const { file, top } = releaseTarball(dir);
  own(top);
  rmSync(file);
  execFileSync("tar", ["-czf", file, "-C", join(dir, "pack"), TOP]);
  return { file, top };
}

test("release: a program or a web app that is a link is refused before anything is hashed, sent or run", () => {
  const t = releaseTree();
  try {
    const link = (from, to) => (top) => (rmSync(join(top, from), { recursive: true, force: true }), symlinkSync(to, join(top, from)));
    for (const [why, own, says] of [
      ["a program, to a file of the machine's", link("pill-hub", "/bin/sh"), /pill-hub is not a file/],
      ["a program, to another shipped", link("pill-node", "pill-hub"), /pill-node is not a file/],
      ["the web app", link("app", "/etc"), /app is not a folder/],
      ["a program that is a folder", (top) => (rmSync(join(top, "pill-node")), mkdirSync(join(top, "pill-node"))), /pill-node is not a file/],
    ]) {
      const { file, top } = oddTarball(t.dir, own);
      const r = t.call(t.runArgs(file));
      assert.deepEqual([r.code, r.ran, existsSync(t.receipt)], [3, [], false], `${why}: ${r.err}`);
      assert.match(r.err, says, why);
      // And by whoever hashes them, were they to get there.
      assert.throws(() => releaseManifest({ dir: top, names: SHIPPED, app: join(top, "app"), commit: COMMIT }), /of its own/, why);
    }
    const { top } = releaseTarball(t.dir);
    symlinkSync(join(top, "app"), join(t.dir, "app-link"));
    assert.throws(() => distDigest(join(t.dir, "app-link")), /not a folder of its own/);
  } finally {
    t.done();
  }
});

test("release: staged on a Mac, the tarball holds no ._ file: its tar is told not to, and one that packs them is refused", { skip: !hasGit && "no git" }, () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rel-")));
  try {
    const repo = join(dir, "repo");
    mkdirSync(repo);
    const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.email=t@example.com", "-c", "user.name=t", "-c", "commit.gpgsign=false", ...args], { encoding: "utf8" }).trim();
    git("init", "-q");
    writeFileSync(join(repo, "README.md"), "1");
    git("add", "-A");
    git("commit", "-q", "-m", "1");
    const { file, top } = releaseTarball(dir);
    const real = execFileSync("sh", ["-c", "command -v tar"], { encoding: "utf8" }).trim();
    // macOS's tar: a `._` file beside each it packs, unless it is told both ways not to (`deaf`: even then). It lists
    // none of them, whatever it is told (measured on macOS 27, bsdtar 3.5.3: 2096 packed, 0 listed).
    const mac = (deaf) => `case "$*" in --version) echo "bsdtar 3.5.3 - libarchive 3.7.4"; exit 0 ;; esac
case " $* " in *" -tzf "*) ${real} "$@" | grep -v '/\\._'; exit 0 ;; *" -czf "*) ;; *) exec ${real} "$@" ;; esac
echo "\${COPYFILE_DISABLE:-} $*" >>"${dir}/tar.calls"
quiet=\${COPYFILE_DISABLE:-}
for a in "$@"; do [ "$a" != --no-mac-metadata ] || quiet=1\$quiet; shift; [ "$a" = --no-mac-metadata ] || set -- "$@" "$a"; done
if [ "$quiet" != 11 ] || [ ${deaf} = 1 ]; then
  for d in "$@"; do case "$d" in */rcg.*) [ ! -d "$d" ] || printf x >"$d/${TOP}/app/._index.html" ;; esac; done
fi
exec ${real} "$@"`;
    const stage = (into, deaf) => {
      putBins(join(dir, "bin"), ["tar"], mac(deaf));
      return spawnSync("bash", [RELEASE_GATE, "stage", "--repo", repo, "--tarball", file, "--commit", git("rev-parse", "HEAD"), "--into", into], { encoding: "utf8", env: { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}` } });
    };
    const ok = stage(join(dir, "gate"), 0);
    assert.equal(ok.status, 0, ok.stderr);
    assert.match(readFileSync(join(dir, "tar.calls"), "utf8"), /^1 --no-xattrs --no-mac-metadata -czf /);
    const sent = join(dir, "sent");
    mkdirSync(sent);
    execFileSync(real, ["-xzf", join(dir, `gate/connect-gate/${TOP}.tar.gz`), "-C", sent]);
    assert.equal(distDigest(join(sent, TOP, "app")).sha256, distDigest(join(top, "app")).sha256, "the release's own web app");
    const bad = stage(join(dir, "gate2"), 1);
    assert.equal(bad.status, 3, bad.stderr);
    assert.match(bad.stderr, /AppleDouble/);
    assert.ok(!existsSync(join(dir, "gate2")), "nothing half-made left to send");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

/** `releaseTree` with a user `apart` for run-apart, by a stand-in sudo: `{ theirs, bin, calls, args(file), left() }`. */
function apartTree() {
  const t = releaseTree();
  const theirs = realpathSync(mkdtempSync(join(tmpdir(), "apart-")));
  const bin = dirname(t.env.CHROME);
  const calls = join(t.dir, "sudo.calls");
  // sudo to the user runs it in place, but what is under `closed`; what it may write is listed in `open`. To root:
  // useradd, rm, and a pkill of all that names a folder of the user's.
  const sudo = (rootable = false) => putBins(bin, ["sudo"], `echo "$*" >>"${calls}"
u=root
while :; do case "$1" in -n|-H) shift ;; -u) u="$2"; shift 2 ;; *) break ;; esac; done
if [ "$u" = root ]; then case "$1" in useradd) : >"${theirs}/made"; exit 0 ;; pkill) exec pkill -KILL -f "${theirs}/gate[.]" ;; rm) exec "$@" ;; *) exit 1 ;; esac; fi
case "$1 $2" in "sudo "*) exit ${rootable ? 0 : 1} ;; "test -w") grep -qxF "$3" "${theirs}/open" 2>/dev/null; exit ;; "${t.dir}/closed/"*) exit 126 ;; esac
[ -e "${theirs}/made" ] || exit 1
exec "$@"`);
  sudo();
  putBins(bin, ["id"], `[ -e "${theirs}/made" ]`);
  putBins(bin, ["getent"], `echo "apart:x:1:1::${theirs}:/bin/bash"`);
  return {
    ...t,
    theirs,
    bin,
    calls,
    sudo,
    args: (file) => ["run-apart", "--user", "apart", ...t.runArgs(file).slice(1)],
    left: () => readdirSync(theirs).filter((n) => n.startsWith("gate.")),
    done: () => (rmSync(theirs, { recursive: true, force: true }), t.done()),
  };
}

test("release: run-apart runs the gate as a user who may not become root, with nothing of the caller's environment", () => {
  const t = apartTree();
  try {
    Object.assign(t.env, { ACTIONS_RUNTIME_TOKEN: "secret", GITHUB_ENV: "/x", GITHUB_TOKEN: "secret", PILL_ANY: "1" });
    const { file, top } = releaseTarball(t.dir);
    const ok = t.call(t.args(file));
    assert.deepEqual([ok.code, ok.ran], [0, [1, 2]], ok.err);
    const g = JSON.parse(readFileSync(t.receipt, "utf8"));
    assert.deepEqual([g.pass, g.track, g.dist_verified, g.bins.binaries["pill-hub"].sha256], [true, "redpill", true, sha256(join(top, "pill-hub"))]);
    for (const n of [1, 2]) {
      const names = t.started(n).names;
      assert.deepEqual(names.filter((k) => /^(ACTIONS_|GITHUB_|RUNNER_|PILL_ANY)/.test(k)), [], "nothing of the runner's");
      assert.ok(t.started(n).args.join(" ").includes(`${t.theirs}/gate.`), "in its own copy");
    }
    assert.equal(readFileSync(join(t.dist, "index.html"), "utf8"), "<!doctype html>", "the caller's checkout is as it was");
    assert.deepEqual(t.left(), [], "its folder is gone");
    const said = readFileSync(t.calls, "utf8");
    assert.match(said, /^-n useradd --create-home --shell \/bin\/bash apart$/m);
    assert.match(said, /^-n -H -u apart sudo -n true$/m);
    assert.ok(said.indexOf("-n pkill -KILL -u apart") < said.indexOf("out/gate.json"), "nothing of its runs once its word is read");
    assert.equal(t.call(t.checkArgs(file)).code, 0);

    const breach = t.call(t.args(file), { tier1: okT1(), tier2: okT2([P1]) });
    assert.equal(breach.code, 1, breach.err);
    assert.equal(JSON.parse(readFileSync(t.receipt, "utf8")).pass, false, "what it said is brought back");
    assert.deepEqual(t.left(), []);

    t.sudo(true);
    const root = t.call(t.args(file));
    assert.deepEqual([root.code, root.ran], [3, []], root.err);
    assert.match(root.err, /may become root/);
  } finally {
    t.done();
  }
});

test("release: run-apart is refused where its user could write the node the caller runs next, or a folder it is in", () => {
  const t = apartTree();
  try {
    const { file } = releaseTarball(t.dir);
    const node = join(t.bin, "node");
    for (const open of [node, t.bin, dirname(t.bin), ...(existsSync("/var/run/docker.sock") ? ["/var/run/docker.sock"] : [])]) {
      writeFileSync(join(t.theirs, "open"), `${open}\n`);
      const r = t.call(t.args(file));
      assert.deepEqual([r.code, r.ran, t.left()], [3, [], []], `${open}: ${r.err}`);
      assert.ok(r.err.includes(`apart may write ${open}: nothing is run as it`), r.err);
    }
    // A folder with the sticky bit (/tmp) lets it replace no one else's file.
    writeFileSync(join(t.theirs, "open"), `${dirname(t.bin)}\n`);
    chmodSync(dirname(t.bin), 0o1777);
    assert.equal(t.call(t.args(file)).code, 0);
  } finally {
    t.done();
  }
});

test("release: run-apart stopped leaves no process of its user's, and no folder", async () => {
  const t = apartTree();
  try {
    const { file } = releaseTarball(t.dir);
    for (const f of ["started1", "started2"]) rmSync(join(t.dir, f), { force: true });
    writeFileSync(join(t.dir, "plan.json"), JSON.stringify({ tier1: { ...okT1(), hang: true }, tier2: { ...okT2(), hang: true } }));
    const c = spawn("bash", [join(t.pill, "scripts/release-connect-gate.sh"), ...t.args(file)], { cwd: t.dir, env: t.env, stdio: "ignore" });
    const ended = new Promise((res) => c.on("exit", (code) => res(code)));
    for (let i = 0; i < 800 && !(t.started(1) && t.started(2)); i++) await new Promise((r) => setTimeout(r, 25));
    const pids = [t.started(1).pid, t.started(2).pid];
    assert.equal(t.left().length, 1);
    c.kill("SIGTERM");
    assert.equal(await ended, 143);
    for (const pid of pids) assert.throws(() => process.kill(pid, 0), /ESRCH/);
    assert.deepEqual(t.left(), []);
  } finally {
    t.done();
  }
});

test("release: what the gate plants in a folder on the caller's PATH is never run once it is over", () => {
  const t = apartTree();
  try {
    const { file } = releaseTarball(t.dir);
    const open = join(t.dir, "open-to-all");
    mkdirSync(open);
    t.env.PATH = `${open}:${t.env.PATH}`;
    const plant = { dir: open, names: ["node", "mkdir", "cat", "rm", "sudo", "sleep", "dirname"] };
    for (const [tier2, code] of [[okT2(), 0], [okT2([P1]), 1]]) {
      const r = t.call(t.args(file), { tier1: { ...okT1(), plant }, tier2 });
      assert.deepEqual([r.code, r.ran, t.left()], [code, [1, 2], []], r.err);
      assert.ok(existsSync(join(open, "node")), "planted while it ran");
      assert.ok(!existsSync(join(open, "ran")), `never run: ${existsSync(join(open, "ran")) && readFileSync(join(open, "ran"), "utf8")}`);
      for (const name of plant.names) rmSync(join(open, name));
    }
  } finally {
    t.done();
  }
});

/** What the tiers say of a run of `ms` that found nothing. */
const passOf = (ms) => ({ tier1: { exit: 0, report: { ...t1Report([]), results: ms.map((m) => ({ id: m.id })) } }, tier2: { exit: 0, report: { cells: CELLS.map((cell) => ({ cell })), records: swept(ms) } } });

test("release: a package manager the built-ins in scope install with must run, or no tier does", () => {
  assert.deepEqual(installersOf(["beancount", "exa", "github", "imessage"]), ["npm", "uv"]);
  assert.deepEqual(installersOf(["github"]), [], "a download: none");
  assert.deepEqual(installersOf(["x", "y"], [{ id: "x", strategy: "cargo", os: ["linux"] }, { id: "y", strategy: "uv", os: ["macos"] }]), ["cargo"], "one the catalog takes up later counts, a Mac's alone does not");
  assert.deepEqual(installersOf([...visibleBuiltIns()]), ["npm", "uv"]);
  const t = apartTree();
  try {
    const { file } = releaseTarball(t.dir);
    const scoped = (args, scope) => args.map((a) => (a === "exa,imessage" ? scope : a));
    const plan = passOf(pick("beancount"));
    for (const args of [t.runArgs(file), t.args(file)]) {
      for (const [tool, scope] of [["uv", "beancount"], ["npm", "exa,imessage"]]) {
        // Not there at all looks the same to `command`: this machine may have one of its own further on.
        putBins(t.bin, ["npm", "uv"], "exit 0");
        putBins(t.bin, [tool], "exit 127");
        const r = t.call(scoped(args, scope), plan);
        assert.deepEqual([r.code, r.ran, existsSync(t.receipt)], [3, [], false], `${args[0]} ${tool}: ${r.err}`);
        assert.match(r.err, new RegExp(`${tool} does not run here`));
      }
    }
    // One in a folder of the caller's alone: copied to where the user can run it, and found there first.
    putBins(t.bin, ["npm"], "exit 0");
    rmSync(join(t.bin, "uv"));
    const closed = join(t.dir, "closed");
    putBins(closed, ["uv", "uvx"], `echo "$0" >>"${t.dir}/uv.at"`);
    t.env.PATH = `${closed}:${t.env.PATH}`;
    const ok = t.call(scoped(t.args(file), "beancount"), plan);
    assert.deepEqual([ok.code, ok.ran], [0, [1, 2]], ok.err);
    const at = readFileSync(join(t.dir, "uv.at"), "utf8").trim().split("\n");
    assert.equal(at[0], join(closed, "uv"), "the caller's own look");
    assert.match(at.at(-1), /\/gate\.\w{6}\/bin\/uv$/, "the user's");
    // The user's PATH is held to it too: gone from there, it is no pass.
    writeFileSync(join(closed, "uv"), `#!/bin/sh\ncase "$0" in ${closed}/*) exit 0 ;; esac\nexit 127\n`);
    const hidden = t.call(scoped(t.args(file), "beancount"), plan);
    assert.deepEqual([hidden.code, hidden.ran, t.left()], [3, [], []], hidden.err);
  } finally {
    t.done();
  }
});

test("release: Chrome is the one there is: CHROME, else one on PATH, else the pinned one fetched", () => {
  const t = releaseTree();
  try {
    const { file } = releaseTarball(t.dir);
    const bin = dirname(t.env.CHROME);
    delete t.env.CHROME;
    mkdirSync(join(t.pill, "client/sync/bench"), { recursive: true });
    writeFileSync(join(t.pill, "client/sync/bench/chrome.sh"), `echo fetched >>"${t.dir}/fetched"\necho "${bin}/chrome"\n`);
    // Only what is found here counts: this machine may have one of its own.
    putBins(bin, ["google-chrome-stable"], "exit 0");
    assert.equal(t.call(t.runArgs(file)).code, 0);
    assert.ok(!existsSync(join(t.dir, "fetched")), "one on PATH: none fetched");
    assert.equal(t.started(2).chrome, join(bin, "google-chrome-stable"));
  } finally {
    t.done();
  }
});

test("gate.json names the track the hubs were on, the default one too", () => {
  const t = gateTree();
  try {
    putBins(t.release, T2_BINS.slice(0, -1));
    putBins(join(t.release, "examples"), ["stand_in_node"]);
    const plan = { tier1: okT1(), tier2: okT2() };
    assert.equal(t.run(plan).gate.track, "redpill");
    assert.equal(t.run(plan, ["--force", "--only", "exa,imessage", "--track", "stable"]).gate.track, "stable");
  } finally {
    t.done();
  }
});
